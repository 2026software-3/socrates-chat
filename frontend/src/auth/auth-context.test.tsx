import { act, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it, vi } from 'vitest'
import { useAuth } from '@/auth/auth-context'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

describe('language picked before logging in', () => {
  async function loginAfterPicking(serverLanguage: 'en' | 'es') {
    let loggedIn = false
    const patches: unknown[] = []
    server.use(
      http.get('/api/me', () =>
        loggedIn ? HttpResponse.json(makeMe({ student: true }, { language: serverLanguage })) : apiError(401, 'unauthorized'),
      ),
      http.post('/api/auth/login', () => {
        loggedIn = true
        return HttpResponse.json({ must_change_password: false })
      }),
      http.patch('/api/me', async ({ request }) => {
        const body = (await request.json()) as { language: 'en' | 'es' }
        patches.push(body)
        serverLanguage = body.language
        return HttpResponse.json(makeMe({ student: true }, { language: body.language }))
      }),
    )
    renderApp(null, { route: '/login' })
    await userEvent.selectOptions(await screen.findByLabelText('語言'), 'es')
    await userEvent.type(await screen.findByLabelText('Número de estudiante o correo electrónico'), 'a@example.com')
    await userEvent.type(screen.getByLabelText('Contraseña'), 'password-123')
    await userEvent.click(screen.getByRole('button', { name: 'Iniciar sesión' }))
    await screen.findByRole('navigation', { name: /主導覽|Main navigation|Navegación principal/ })
    return patches
  }

  it('keeps the chosen language and saves it to the account', async () => {
    const patches = await loginAfterPicking('en')
    await waitFor(() => expect(patches).toEqual([{ language: 'es' }]))
    expect(document.documentElement.lang).toBe('es')
  })

  it('does not patch when the server already agrees', async () => {
    const patches = await loginAfterPicking('es')
    expect(patches).toEqual([])
    expect(document.documentElement.lang).toBe('es')
  })
})

describe('a leftover pre-login pick must not reach the next account', () => {
  const KEY = 'lang-picked-before-login'
  const stored = (lang: string, ageMs: number) => JSON.stringify({ lang, at: Date.now() - ageMs })

  function trackPatches(me: ReturnType<typeof makeMe> | null) {
    const patches: unknown[] = []
    server.use(
      http.get('/api/me', () => (me ? HttpResponse.json(me) : apiError(401, 'unauthorized'))),
      http.patch('/api/me', async ({ request }) => {
        patches.push(await request.json())
        return HttpResponse.json(me)
      }),
    )
    return patches
  }

  it('ignores a pick older than ten minutes', async () => {
    sessionStorage.setItem(KEY, stored('es', 11 * 60_000))
    const patches = trackPatches(makeMe({ student: true }, { language: 'en' }))
    renderApp(null, { route: '/' })
    await screen.findByRole('navigation', { name: /主導覽|Main navigation|Navegación principal/ })
    expect(patches).toEqual([])
    expect(sessionStorage.getItem(KEY)).toBeNull()
  })

  it('still applies a recent pick, as after the Google redirect', async () => {
    sessionStorage.setItem(KEY, stored('es', 30_000))
    const patches = trackPatches(makeMe({ student: true }, { language: 'en' }))
    renderApp(null, { route: '/' })
    await waitFor(() => expect(patches).toEqual([{ language: 'es' }]))
  })

  it('drops a pick left from before this page load when nobody is signed in', async () => {
    sessionStorage.setItem(KEY, stored('es', 60_000))
    trackPatches(null)
    renderApp(null, { route: '/login' })
    await screen.findByLabelText('學號或電子郵件')
    await waitFor(() => expect(sessionStorage.getItem(KEY)).toBeNull())
  })

  it('drops the pick on logout', async () => {
    trackPatches(makeMe({ student: true }))
    function LogoutButton() {
      const auth = useAuth()
      return <button onClick={() => void auth.logout()}>bye</button>
    }
    server.use(http.post('/api/auth/logout', () => new HttpResponse(null, { status: 204 })))
    renderApp(<LogoutButton />, { route: '/' })
    await userEvent.click(await screen.findByRole('button', { name: 'bye' }))
    sessionStorage.setItem(KEY, stored('es', 1_000))
    await userEvent.click(screen.getByRole('button', { name: 'bye' }))
    await waitFor(() => expect(sessionStorage.getItem(KEY)).toBeNull())
  })
})

describe('another tab of this browser signs in with a different account', () => {
  const teacher = makeMe({ teacher: true }, { id: '00000000-0000-4000-8000-00000000000a' })
  const student = makeMe({ student: true }, { id: '00000000-0000-4000-8000-00000000000b' })

  /** 瀏覽器只對「其他」分頁發 storage 事件；測試裡只有一個 window，由這裡代發。 */
  function announce(id: string) {
    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key: 'signed-in-account', newValue: id }))
    })
  }

  function signInElsewhere(me: typeof teacher) {
    mockMe(me)
    announce(me.id)
  }

  async function openClassroomsAsTeacher() {
    mockMe(teacher)
    server.use(http.get('/api/classrooms', () => HttpResponse.json([])))
    renderApp(null, { route: '/teacher/classrooms' })
    await screen.findByRole('heading', { level: 1, name: '我的教室' })
  }

  it('announces its account to other tabs without leaving it on the device', async () => {
    const setItem = vi.spyOn(localStorage, 'setItem')
    await openClassroomsAsTeacher()
    expect(setItem).toHaveBeenCalledWith('signed-in-account', teacher.id)
    expect(localStorage.getItem('signed-in-account')).toBeNull()
    setItem.mockRestore()
  })

  it('explains the switch instead of leaving a page that answers 403', async () => {
    await openClassroomsAsTeacher()
    signInElsewhere(student)
    expect(await screen.findByRole('alertdialog', { name: '你已在另一個分頁登入其他帳號' })).toBeInTheDocument()
    // 整頁重新載入，前一個帳號留在記憶體裡的資料才會清掉
    expect(screen.getByRole('link', { name: '改用目前登入的帳號' })).toHaveAttribute('href', '/')
  })

  it('returns to the same page when the original account signs in again', async () => {
    await openClassroomsAsTeacher()
    signInElsewhere(student)
    await screen.findByRole('alertdialog')
    signInElsewhere(teacher)
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(screen.getByRole('heading', { level: 1, name: '我的教室' })).toBeInTheDocument()
  })

  it('ignores a late announcement from a tab that loaded the previous account', async () => {
    await openClassroomsAsTeacher()
    const setItem = vi.spyOn(localStorage, 'setItem')
    announce(student.id)
    // cookie 仍是教師：不提醒，並把目前的帳號告訴那個過期的分頁
    await waitFor(() => expect(setItem).toHaveBeenCalledWith('signed-in-account', teacher.id))
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    setItem.mockRestore()
  })

  it('notices a switch announced while this tab was still loading', async () => {
    let answer = () => {}
    const held = new Promise<void>((resolve) => { answer = resolve })
    let asked = false
    server.use(http.get('/api/me', async () => {
      if (asked) return HttpResponse.json(student)
      asked = true
      await held
      return HttpResponse.json(teacher)
    }), http.get('/api/classrooms', () => HttpResponse.json([])))
    renderApp(null, { route: '/teacher/classrooms' })
    await waitFor(() => expect(asked).toBe(true))
    announce(student.id)
    answer()
    expect(await screen.findByRole('alertdialog', { name: '你已在另一個分頁登入其他帳號' })).toBeInTheDocument()
  })

  it('leaves the login page alone', async () => {
    mockMe(null)
    renderApp(null, { route: '/login' })
    await screen.findByLabelText('學號或電子郵件')
    signInElsewhere(student)
    expect(screen.getByLabelText('學號或電子郵件')).toBeInTheDocument()
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
  })
})
