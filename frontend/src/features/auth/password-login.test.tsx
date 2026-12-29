import { act, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { apiError, gatewayError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

describe('built-in login', () => {
  it('shows an account/password form next to the Google button', async () => {
    mockMe(null)
    renderApp(null, { route: '/login' })
    expect(await screen.findByLabelText('學號或電子郵件')).toBeInTheDocument()
    expect(screen.getByLabelText('密碼')).toHaveAttribute('type', 'password')
    expect(screen.getByRole('button', { name: '登入' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '使用 Google 登入' })).toBeInTheDocument()
  })

  it('posts credentials and enters the app on success', async () => {
    let body: unknown
    let loggedIn = false
    server.use(
      http.get('/api/me', () => (loggedIn ? HttpResponse.json(makeMe({ student: true })) : apiError(401, 'unauthorized'))),
      http.post('/api/auth/login', async ({ request }) => {
        body = await request.json()
        loggedIn = true
        return HttpResponse.json({ must_change_password: false })
      }),
    )
    renderApp(null, { route: '/login' })
    await userEvent.type(await screen.findByLabelText('學號或電子郵件'), 'a@example.com')
    await userEvent.type(screen.getByLabelText('密碼'), 'password-123')
    await userEvent.click(screen.getByRole('button', { name: '登入' }))
    expect(await screen.findByRole('navigation', { name: '主導覽' })).toBeInTheDocument()
    expect(body).toEqual({ account: 'a@example.com', password: 'password-123' })
  })

  it('shows the password on request and hides it again on submit', async () => {
    mockMe(null)
    server.use(http.post('/api/auth/login', () => apiError(401, 'invalid_credentials')))
    renderApp(null, { route: '/login' })
    await userEvent.type(await screen.findByLabelText('學號或電子郵件'), 'a@example.com')
    const password = screen.getByLabelText('密碼')
    await userEvent.type(password, 'password-123')
    await userEvent.click(screen.getByRole('button', { name: '顯示密碼' }))
    expect(password).toHaveAttribute('type', 'text')
    expect(password).toHaveFocus()
    await userEvent.click(screen.getByRole('button', { name: '登入' }))
    expect(await screen.findByRole('alert')).toBeInTheDocument()
    expect(password).toHaveAttribute('type', 'password')
    expect(password).toHaveValue('password-123')
  })

  it('lets a student sign in with a student id', async () => {
    let body: unknown
    server.use(
      http.get('/api/me', () => apiError(401, 'unauthorized')),
      http.post('/api/auth/login', async ({ request }) => {
        body = await request.json()
        return HttpResponse.json({ must_change_password: true })
      }),
    )
    renderApp(null, { route: '/login' })
    const account = await screen.findByLabelText('學號或電子郵件')
    expect(account).toHaveAttribute('type', 'text')
    await userEvent.type(account, ' 12345678a ')
    await userEvent.type(screen.getByLabelText('密碼'), 'password-123')
    await userEvent.click(screen.getByRole('button', { name: '登入' }))
    await waitFor(() => expect(body).toEqual({ account: '12345678a', password: 'password-123' }))
  })

  it.each([
    ['invalid_credentials', 401, '學號、電子郵件或密碼錯誤。'],
    ['too_many_attempts', 429, '嘗試次數過多，請 15 分鐘後再試。'],
  ])('shows a translated message for %s', async (code, status, text) => {
    mockMe(null)
    server.use(http.post('/api/auth/login', () => apiError(status, code)))
    renderApp(null, { route: '/login' })
    await userEvent.type(await screen.findByLabelText('學號或電子郵件'), 'a@example.com')
    await userEvent.type(screen.getByLabelText('密碼'), 'wrong-password')
    await userEvent.click(screen.getByRole('button', { name: '登入' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(text)
  })
})

describe('the password is right but the account cannot be read yet', () => {
  afterEach(() => { vi.restoreAllMocks() })

  /** 登入成功後，讀取帳號依序得到 answers，用完就成功。 */
  async function signIn(...answers: (() => Response | Promise<Response>)[]) {
    let signedIn = false
    server.use(
      http.get('/api/me', () => {
        if (!signedIn) return apiError(401, 'unauthorized')
        return answers.shift()?.() ?? HttpResponse.json(makeMe({ student: true }))
      }),
      http.post('/api/auth/login', () => {
        signedIn = true
        return HttpResponse.json({ must_change_password: false })
      }),
    )
    renderApp(null, { route: '/login' })
    await userEvent.type(await screen.findByLabelText('學號或電子郵件'), 'a@example.com')
    await userEvent.type(screen.getByLabelText('密碼'), 'password-123')
    await userEvent.click(screen.getByRole('button', { name: '登入' }))
  }

  async function retryAfter(message: string) {
    expect(await screen.findByRole('alert')).toHaveTextContent(message)
    expect(screen.getByLabelText('密碼')).toHaveValue('password-123')
    expect(document.querySelector('.entry-passage')).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: '登入' }))
    expect(await screen.findByRole('navigation', { name: '主導覽' })).toBeInTheDocument()
  }

  it.each([
    ['no connection', () => HttpResponse.error(), '無法連線到伺服器，請檢查網路後再試。'],
    ['429', () => gatewayError(429, 'rate_limited'), '請求過於頻繁，請稍後再試。'],
    ['500', () => apiError(500, 'internal'), '系統發生錯誤，請稍後再試。'],
  ])('says why and lets the student in on the next try: %s', async (_, answer, message) => {
    await signIn(answer)
    await retryAfter(message)
  })

  it('does not wait forever', async () => {
    const limit = new AbortController()
    vi.spyOn(AbortSignal, 'timeout').mockReturnValueOnce(limit.signal)
    let asked = false
    await signIn(() => {
      asked = true
      return new Promise<never>(() => {})
    })
    await waitFor(() => expect(asked).toBe(true))
    act(() => limit.abort(new DOMException('timed out', 'TimeoutError')))
    await retryAfter('無法連線到伺服器，請檢查網路後再試。')
  })

  it('shows the maintenance page when the system is closed', async () => {
    await signIn(() => apiError(503, 'maintenance'))
    expect(await screen.findByRole('heading', { name: '系統維護中' })).toBeInTheDocument()
  })

  it('offers a retry after coming back from Google', async () => {
    server.use(http.get('/api/me', () => apiError(500, 'internal')))
    renderApp(null, { route: '/' })
    const retry = await screen.findByRole('button', { name: '重試' })
    mockMe(makeMe({ student: true }))
    await userEvent.click(retry)
    expect(await screen.findByRole('navigation', { name: '主導覽' })).toBeInTheDocument()
  })
})

describe('forced password change', () => {
  const tempMe = () => makeMe({ student: true }, { must_change_password: true })

  it('sends accounts on a temporary password to the change page, hiding navigation', async () => {
    mockMe(tempMe())
    renderApp(null, { route: '/' })
    expect(await screen.findByRole('heading', { name: '更改密碼' })).toBeInTheDocument()
    expect(screen.queryByRole('navigation', { name: '主導覽' })).not.toBeInTheDocument()
  })

  it('keeps password-manager hints, length limits and the rule text on the fields', async () => {
    mockMe(tempMe())
    renderApp(null, { route: '/' })
    expect(await screen.findByLabelText('目前密碼')).toHaveAttribute('autocomplete', 'current-password')
    const next = screen.getByLabelText('新密碼')
    expect(next).toHaveAttribute('autocomplete', 'new-password')
    expect(next).toHaveAttribute('minlength', '8')
    expect(next).toHaveAttribute('maxlength', '128')
    expect(next).toHaveAccessibleDescription('長度 8 到 128 個字元。')
    expect(screen.getByLabelText('確認新密碼')).toHaveAttribute('autocomplete', 'new-password')
  })

  it('rejects mismatched confirmation without calling the API', async () => {
    mockMe(tempMe())
    renderApp(null, { route: '/' })
    await userEvent.type(await screen.findByLabelText('目前密碼'), 'temp-password')
    await userEvent.type(screen.getByLabelText('新密碼'), 'new-password-1')
    await userEvent.type(screen.getByLabelText('確認新密碼'), 'new-password-2')
    await userEvent.click(screen.getByRole('button', { name: '更改密碼' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('兩次輸入的新密碼不一致。')
    expect(screen.getByLabelText('確認新密碼')).toBeInvalid()
    expect(screen.getByLabelText('確認新密碼')).toHaveAccessibleDescription('兩次輸入的新密碼不一致。')
  })

  it('changes the password then releases the account into the app', async () => {
    let changed = false
    let body: unknown
    server.use(
      http.get('/api/me', () => HttpResponse.json(changed ? makeMe({ student: true }) : tempMe())),
      http.post('/api/auth/change-password', async ({ request }) => {
        body = await request.json()
        changed = true
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderApp(null, { route: '/' })
    await userEvent.type(await screen.findByLabelText('目前密碼'), 'temp-password')
    await userEvent.type(screen.getByLabelText('新密碼'), 'new-password-1')
    await userEvent.type(screen.getByLabelText('確認新密碼'), 'new-password-1')
    await userEvent.click(screen.getByRole('button', { name: '更改密碼' }))
    expect(await screen.findByRole('navigation', { name: '主導覽' })).toBeInTheDocument()
    expect(body).toEqual({ current_password: 'temp-password', new_password: 'new-password-1' })
  })

  it.each([
    ['invalid_current_password', '目前密碼不正確。'],
    ['invalid_new_password', '新密碼長度需介於 8 到 128 個字元。'],
    ['password_unchanged', '新密碼不能與目前密碼相同。'],
  ])('shows a translated message for %s', async (code, text) => {
    mockMe(tempMe())
    server.use(http.post('/api/auth/change-password', () => apiError(400, code)))
    renderApp(null, { route: '/' })
    await userEvent.type(await screen.findByLabelText('目前密碼'), 'temp-password')
    await userEvent.type(screen.getByLabelText('新密碼'), 'new-password-1')
    await userEvent.type(screen.getByLabelText('確認新密碼'), 'new-password-1')
    await userEvent.click(screen.getByRole('button', { name: '更改密碼' }))
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(text))
  })
})

describe('demo accounts panel', () => {
  const accounts = [
    { role: 'teacher', label: '示範教師', account: 'demo.teacher@example.com', password: 'Teacher-Demo-2026', language: 'zh-TW' },
    { role: 'student', label: '王小明', account: '11500001A', password: 'Student-Demo-2026', language: 'zh-TW' },
    { role: 'student', label: 'Emma Carter', account: '11500009J', password: 'Student-Demo-2026', language: 'en' },
  ]

  it('is hidden when the backend is not in demo mode', async () => {
    mockMe(null)
    renderApp(null, { route: '/login' })
    await screen.findByLabelText('學號或電子郵件')
    expect(screen.queryByText('示範帳號')).not.toBeInTheDocument()
  })

  it('fills the account and password without submitting', async () => {
    let posted = false
    mockMe(null)
    server.use(
      http.get('/api/demo/accounts', () => HttpResponse.json({ accounts })),
      http.post('/api/auth/login', () => {
        posted = true
        return HttpResponse.json({ must_change_password: false })
      }),
    )
    renderApp(null, { route: '/login' })
    await userEvent.click(await screen.findByRole('button', { name: /示範教師/ }))
    expect(screen.getByLabelText('學號或電子郵件')).toHaveValue('demo.teacher@example.com')
    expect(screen.getByLabelText('密碼')).toHaveValue('Teacher-Demo-2026')
    await userEvent.click(screen.getByRole('button', { name: /Emma Carter/ }))
    expect(screen.getByLabelText('學號或電子郵件')).toHaveValue('11500009J')
    expect(screen.getByLabelText('密碼')).toHaveValue('Student-Demo-2026')
    expect(posted).toBe(false)
  })
})
