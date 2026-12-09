import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import type { Lang } from '@/i18n/define'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

function mockProfileApi(initial: string | null, language: Lang = 'zh-TW') {
  let name = initial
  const patches: unknown[] = []
  server.use(
    http.get('/api/dashboard/me', () =>
      HttpResponse.json({
        total_conversations: 0,
        completed: 0,
        total_turns: 0,
        in_progress: 0,
        conversations_30d: 0,
        conversations_7d: 0,
        points_earned: 0,
        recent: [],
      }),
    ),
    http.get('/api/me', () => HttpResponse.json(makeMe({ teacher: true }, { display_name: name, language }))),
    http.patch('/api/me', async ({ request }) => {
      const body = (await request.json()) as { display_name: string | null }
      patches.push(body)
      name = body.display_name?.trim() || '匯入姓名'
      return HttpResponse.json(makeMe({ teacher: true }, { display_name: name, language }))
    }),
  )
  return patches
}

/** 教師與管理者的「個人設定」表單；學生改用個人檔案名片的就地編輯（見 account/student-profile.test.tsx）。 */
describe('profile form on the account page', () => {
  it('starts with the current name, which the topbar shows too', async () => {
    mockProfileApi('小明')
    renderApp(null, { route: '/account' })
    const banner = await screen.findByRole('banner')
    expect(within(banner).getByRole('button', { name: '小明' })).toBeInTheDocument()
    expect(await screen.findByRole('heading', { name: '個人設定' })).toBeInTheDocument()
    expect(screen.getByLabelText('顯示名稱')).toHaveValue('小明')
  })

  it('shows the email in the topbar account button when there is no name yet', async () => {
    mockProfileApi(null)
    renderApp(null, { route: '/' })
    const banner = await screen.findByRole('banner')
    expect(within(banner).getByRole('button', { name: 'user@example.com' })).toBeInTheDocument()
  })

  it('counts Unicode characters (an emoji is one) and never rewrites what the user typed', async () => {
    mockProfileApi(null)
    renderApp(null, { route: '/account' })
    const input = await screen.findByLabelText('顯示名稱')
    await userEvent.type(input, '😀'.repeat(30))
    expect(screen.getByText('30 / 30')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '儲存' })).toBeEnabled()
    await userEvent.type(input, '😀')
    expect((input as HTMLInputElement).value).toBe('😀'.repeat(31))
    expect(screen.getByText('31 / 30')).toBeInTheDocument()
    expect(screen.getByText('顯示名稱最多 30 個字元，請縮短後再儲存。')).toBeInTheDocument()
    expect(input).toBeInvalid()
    expect(screen.getByRole('button', { name: '儲存' })).toBeDisabled()
  })

  it('warns instead of silently truncating a long paste, and recovers once shortened', async () => {
    const patches = mockProfileApi(null)
    renderApp(null, { route: '/account' })
    const input = await screen.findByLabelText('顯示名稱')
    await userEvent.click(input)
    await userEvent.paste('字'.repeat(35))
    expect((input as HTMLInputElement).value).toBe('字'.repeat(35))
    expect(screen.getByText('35 / 30')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '儲存' })).toBeDisabled()
    await userEvent.type(input, '{Backspace}'.repeat(5))
    expect(screen.getByRole('button', { name: '儲存' })).toBeEnabled()
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    expect(await screen.findByRole('status')).toHaveTextContent('已儲存')
    expect(patches).toEqual([{ display_name: '字'.repeat(30) }])
  })

  it('measures the length after trimming, like the backend', async () => {
    mockProfileApi(null)
    renderApp(null, { route: '/account' })
    const input = await screen.findByLabelText('顯示名稱')
    await userEvent.click(input)
    await userEvent.paste(`  ${'字'.repeat(30)}  `)
    expect(screen.getByText('30 / 30')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '儲存' })).toBeEnabled()
  })

  it('saves the new name and updates the header', async () => {
    const patches = mockProfileApi('小明')
    renderApp(null, { route: '/account' })
    const input = await screen.findByLabelText('顯示名稱')
    await userEvent.clear(input)
    await userEvent.type(input, '阿華')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    expect(await screen.findByRole('status')).toHaveTextContent('已儲存')
    expect(patches).toEqual([{ display_name: '阿華' }])
    expect(within(screen.getByRole('banner')).getByRole('button', { name: '阿華' })).toBeInTheDocument()
  })

  it.each([
    ['zh-TW', '最多 30 個字元。留空會顯示匯入名單時的姓名。'],
    ['en', 'Up to 30 characters. Leave blank to show the name from the imported roster.'],
    ['es', 'Hasta 30 caracteres. Deja el campo vacío para mostrar el nombre de la lista importada.'],
  ] as const)('explains the imported-name fallback in %s', async (language, hint) => {
    mockProfileApi('小明', language)
    renderApp(null, { route: '/dashboard', lang: language })
    expect(await screen.findByText(hint, { exact: false })).toBeInTheDocument()
  })

  it('clearing the field sends null and displays the imported name returned by the API', async () => {
    const patches = mockProfileApi('小明')
    renderApp(null, { route: '/account' })
    await userEvent.clear(await screen.findByLabelText('顯示名稱'))
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    expect(await screen.findByRole('status')).toHaveTextContent('已儲存')
    expect(patches).toEqual([{ display_name: null }])
    expect(within(screen.getByRole('banner')).getByRole('button', { name: '匯入姓名' })).toBeInTheDocument()
    expect(screen.getByLabelText('顯示名稱')).toHaveValue('匯入姓名')
  })

  it('shows a translated message when the server rejects the name', async () => {
    mockProfileApi('小明')
    server.use(http.patch('/api/me', () => apiError(400, 'invalid_display_name')))
    renderApp(null, { route: '/account' })
    await userEvent.type(await screen.findByLabelText('顯示名稱'), '1')
    await userEvent.click(screen.getByRole('button', { name: '儲存' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('顯示名稱太長或含有不允許的字元')
  })

  it('links teachers with a built-in password to /account from the account menu', async () => {
    mockMe(makeMe({ teacher: true }))
    renderApp(null, { route: '/' })
    const trigger = await within(await screen.findByRole('banner')).findByRole('button', { name: 'Test User' })
    await userEvent.click(trigger)
    expect(screen.getByRole('link', { name: '個人設定' })).toHaveAttribute('href', '/account')
  })
})
