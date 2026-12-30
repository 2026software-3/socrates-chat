import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import type { Me, Roles } from '@/lib/types'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

/**
 * `/account`（F-37、S-18、F-41.17、#867）：
 * - 學生：主標題為「個人檔案」，分成「個人檔案」「統計資料」「隱私設定」三個頁籤。
 * - 教師與管理者：主標題為「帳號」，沿用學生個人檔案的 Vedute 名片與「安全設定」（更改密碼）；全部使用合成資料。
 */

const emptyDashboard = {
  total_conversations: 0,
  completed: 0,
  total_turns: 0,
  in_progress: 0,
  conversations_30d: 0,
  conversations_7d: 0,
  points_earned: 0,
  recent: [],
}

/** 學生的個人檔案（統計資料頁籤）會讀個人儀表板與點數；教師與管理者不會（見下面的測試）。 */
function mockDashboard(data: object = emptyDashboard, balance = 120) {
  server.use(
    http.get('/api/dashboard/me', () => HttpResponse.json(data)),
    http.get('/api/points', () => HttpResponse.json({ balance })),
    http.get('/api/catalog', () => HttpResponse.json({ activities: [], topics: [] })),
  )
}

const openStaff = async (roles: Partial<Roles>, overrides: Partial<Me> = {}) => {
  mockMe(makeMe(roles, overrides))
  renderApp(null, { route: '/account' })
  await screen.findByRole('heading', { level: 1, name: '帳號' })
}

const openStudent = async (overrides: Partial<Me> = {}, dashboard: object = emptyDashboard, balance = 120) => {
  mockDashboard(dashboard, balance)
  mockMe(makeMe({ student: true }, overrides))
  renderApp(null, { route: '/account' })
  await screen.findByRole('heading', { level: 1, name: '個人檔案' })
}

/** 「更改密碼」是頁面上的一個按鈕，表單在按下後的彈出視窗裡（S-18）。 */
const changeButton = () => screen.getByRole('button', { name: '更改密碼' })
const noChangeButton = () => expect(screen.queryByRole('button', { name: '更改密碼' })).not.toBeInTheDocument()
const dialogForm = () => screen.getByRole('dialog', { name: '更改密碼' })

async function openDialog() {
  await userEvent.click(changeButton())
  return within(await screen.findByRole('dialog', { name: '更改密碼' }))
}

async function fillPasswordDialog(current: string, next: string, confirm: string) {
  const form = await openDialog()
  await userEvent.type(form.getByLabelText('目前密碼'), current)
  await userEvent.type(form.getByLabelText('新密碼'), next)
  await userEvent.type(form.getByLabelText('確認新密碼'), confirm)
  await userEvent.click(form.getByRole('button', { name: '更改密碼' }))
  return form
}

const staffCard = () => screen.getByRole('region', { name: '帳號' })
const securitySection = () => screen.getByRole('region', { name: '安全設定' })

function mockStaffProfileApi(roles: Partial<Roles>, initial: string | null) {
  let name = initial
  const patches: unknown[] = []
  server.use(
    http.get('/api/me', () => HttpResponse.json(makeMe(roles, { display_name: name }))),
    http.patch('/api/me', async ({ request }) => {
      const body = (await request.json()) as { display_name: string }
      patches.push(body)
      name = body.display_name.trim()
      return HttpResponse.json(makeMe(roles, { display_name: name }))
    }),
  )
  return patches
}

describe('student number on the profile', () => {
  it('shows the student’s own number as read-only text', async () => {
    await openStudent({ student_number: '12345678A' })
    expect(screen.getByText('學號')).toBeVisible()
    expect(screen.getByText('12345678A')).toBeVisible()
    expect(screen.queryByDisplayValue('12345678A')).toBeNull()
  })

  it.each([null, undefined])('omits the row when the number is %s', async (student_number) => {
    await openStudent({ student_number })
    expect(screen.queryByText('學號')).toBeNull()
    expect(screen.queryByText('null')).toBeNull()
  })

  it.each(['teacher', 'admin'] as const)('omits the number from the %s account', async (role) => {
    await openStaff({ [role]: true }, { student_number: '12345678A' })
    expect(screen.queryByText('學號')).toBeNull()
    expect(screen.queryByText('12345678A')).toBeNull()
  })
})

describe('the account page for teachers and admins (Vedute layout)', () => {
  it.each<[string, Partial<Roles>, string]>([
    ['a teacher', { teacher: true }, '教師'],
    ['an admin-only account', { admin: true }, '管理者'],
    ['a teacher who is also an admin', { teacher: true, admin: true }, '管理者、教師'],
  ])('renders the Vedute profile card and security settings for %s without tabs, classrooms, or Google link', async (_label, roles, roleText) => {
    await openStaff(roles)
    const card = within(staffCard())
    expect(card.getByText('Test User')).toBeInTheDocument()
    expect(card.getByRole('button', { name: '編輯顯示名稱' })).toBeInTheDocument()
    expect(card.getByText('電子郵件')).toBeInTheDocument()
    expect(card.getByText('user@example.com')).toBeInTheDocument()
    expect(card.getByText('角色')).toBeInTheDocument()
    expect(card.getByText(roleText)).toBeInTheDocument()
    expect(card.queryByText('所屬教室')).not.toBeInTheDocument()

    const security = within(securitySection())
    expect(security.getByRole('heading', { level: 2, name: '安全設定' })).toBeInTheDocument()
    expect(security.getByRole('button', { name: '更改密碼' })).toHaveAttribute('type', 'button')
    expect(security.queryByRole('heading', { name: 'Google 帳號' })).not.toBeInTheDocument()
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument()
  })

  it.each<[string, Partial<Roles>]>([
    ['a teacher', { teacher: true }],
    ['an admin-only account', { admin: true }],
  ])('lets %s edit their display name in place and updates the topbar', async (_label, roles) => {
    const patches = mockStaffProfileApi(roles, '舊名稱')
    renderApp(null, { route: '/account' })
    const card = await screen.findByRole('region', { name: '帳號' })
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    const input = within(card).getByLabelText('顯示名稱')
    expect(input).toHaveValue('舊名稱')
    await userEvent.clear(input)
    await userEvent.type(input, '  王老師  ')
    await userEvent.click(within(card).getByRole('button', { name: '儲存' }))

    expect(await within(card).findByText('王老師')).toBeInTheDocument()
    expect(within(card).queryByLabelText('顯示名稱')).not.toBeInTheDocument()
    expect(patches).toEqual([{ display_name: '王老師' }])
    expect(within(screen.getByRole('banner')).getByRole('button', { name: '王老師' })).toBeInTheDocument()
  })

  it('refuses an empty display name on the staff profile card, matching the student card', async () => {
    const patches = mockStaffProfileApi({ teacher: true }, '王老師')
    renderApp(null, { route: '/account' })
    const card = await screen.findByRole('region', { name: '帳號' })
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    await userEvent.clear(within(card).getByLabelText('顯示名稱'))
    await userEvent.click(within(card).getByRole('button', { name: '儲存' }))

    expect(within(card).getByText('名稱不可空白，請重新輸入。')).toBeInTheDocument()
    expect(within(card).getByLabelText('顯示名稱')).toHaveAttribute('aria-invalid', 'true')
    expect(patches).toEqual([])
  })

  it('shows placeholder instead of email when a staff account has no display name yet', async () => {
    await openStaff({ teacher: true }, { display_name: null })
    expect(within(staffCard()).getByText('尚未設定顯示名稱')).toBeInTheDocument()
  })

  it('counts Unicode characters like the backend and applies the 50-character limit to staff', async () => {
    const patches = mockStaffProfileApi({ teacher: true }, null)
    renderApp(null, { route: '/account' })
    const card = await screen.findByRole('region', { name: '帳號' })
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    const input = within(card).getByLabelText('顯示名稱')
    await userEvent.type(input, '😀'.repeat(50))
    expect(within(card).queryByText(/最多 50 個字元/)).not.toBeInTheDocument()

    await userEvent.type(input, '😀')
    expect((input as HTMLInputElement).value).toBe('😀'.repeat(51))
    expect(within(card).getByText('顯示名稱最多 50 個字元，請縮短後再儲存。')).toBeInTheDocument()
    await userEvent.click(within(card).getByRole('button', { name: '儲存' }))
    expect(patches).toEqual([])
  })

  it('stays in edit mode and keeps typed text when saving fails', async () => {
    mockStaffProfileApi({ admin: true }, '管理員')
    server.use(http.patch('/api/me', () => apiError(400, 'invalid_display_name')))
    renderApp(null, { route: '/account' })
    const card = await screen.findByRole('region', { name: '帳號' })
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    const input = within(card).getByLabelText('顯示名稱')
    await userEvent.clear(input)
    await userEvent.type(input, '新名稱')
    await userEvent.click(within(card).getByRole('button', { name: '儲存' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('顯示名稱太長或含有不允許的字元')
    expect(within(card).getByLabelText('顯示名稱')).toHaveValue('新名稱')
  })

  it('cancels in-place name editing with Escape or cancel button without saving', async () => {
    const patches = mockStaffProfileApi({ teacher: true }, '王老師')
    renderApp(null, { route: '/account' })
    const card = await screen.findByRole('region', { name: '帳號' })
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    await userEvent.type(within(card).getByLabelText('顯示名稱'), '改了')
    await userEvent.click(within(card).getByRole('button', { name: '取消' }))
    expect(within(card).getByText('王老師')).toBeInTheDocument()

    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    await userEvent.type(within(card).getByLabelText('顯示名稱'), '{Escape}')
    expect(within(card).queryByLabelText('顯示名稱')).not.toBeInTheDocument()
    expect(patches).toEqual([])
  })

  it('changing the password never saves the display name of a teacher either', async () => {
    const patches = mockStaffProfileApi({ teacher: true }, '王老師')
    server.use(http.post('/api/auth/change-password', () => new HttpResponse(null, { status: 204 })))
    renderApp(null, { route: '/account' })
    await screen.findByRole('region', { name: '帳號' })
    await fillPasswordDialog('old-pass-123', 'new-pass-456', 'new-pass-456')
    expect(await screen.findByRole('status')).toHaveTextContent('密碼已更改，其他裝置已登出。')
    expect(patches).toEqual([])
  })

  it.each<[string, Partial<Roles>]>([
    ['a teacher', { teacher: true }],
    ['an admin-only account', { admin: true }],
  ])('keeps the change-password form out of the page for %s until the button is pressed', async (_label, roles) => {
    await openStaff(roles)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('目前密碼')).not.toBeInTheDocument()
    const form = await openDialog()
    expect(form.getByLabelText('目前密碼')).toHaveAttribute('autocomplete', 'current-password')
    expect(form.getByLabelText('新密碼')).toHaveAttribute('autocomplete', 'new-password')
    expect(form.getByLabelText('新密碼')).toHaveAccessibleDescription('長度 8 到 128 個字元。')
    expect(form.getByLabelText('確認新密碼')).toHaveAttribute('autocomplete', 'new-password')
  })

  it('closes the change-password dialog from the cancel button without sending anything', async () => {
    let posts = 0
    server.use(http.post('/api/auth/change-password', () => {
      posts += 1
      return new HttpResponse(null, { status: 204 })
    }))
    await openStaff({ teacher: true })
    const form = await openDialog()
    await userEvent.type(form.getByLabelText('目前密碼'), 'old-pass-123')
    await userEvent.click(form.getByRole('button', { name: '取消' }))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(changeButton()).toHaveFocus()
    expect(posts).toBe(0)
  })

  it('does not send an admin-only account back to the operations home', async () => {
    await openStaff({ admin: true })
    expect(screen.queryByRole('heading', { name: '系統維運' })).not.toBeInTheDocument()
    expect(changeButton()).toBeInTheDocument()
  })

  it('changes the password from /account, clears fields on reopen, and dismisses prior toast', async () => {
    const posts: unknown[] = []
    server.use(
      http.post('/api/auth/change-password', async ({ request }) => {
        posts.push(await request.json())
        return new HttpResponse(null, { status: 204 })
      }),
    )
    await openStaff({ teacher: true })
    await fillPasswordDialog('old-pass-123', 'new-pass-456', 'new-pass-456')
    expect(await screen.findByRole('status')).toHaveTextContent('密碼已更改，其他裝置已登出。')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(posts).toEqual([{ current_password: 'old-pass-123', new_password: 'new-pass-456' }])

    const reopened = await openDialog()
    expect(reopened.getByLabelText('目前密碼')).toHaveValue('')
    expect(reopened.getByLabelText('新密碼')).toHaveValue('')
    expect(reopened.getByLabelText('確認新密碼')).toHaveValue('')
  })

  it('does not call the backend when the two new passwords differ', async () => {
    let called = false
    server.use(
      http.post('/api/auth/change-password', () => {
        called = true
        return new HttpResponse(null, { status: 204 })
      }),
    )
    await openStaff({ teacher: true })
    const form = await fillPasswordDialog('old-pass-123', 'new-pass-456', 'new-pass-457')
    expect(await form.findByRole('alert')).toHaveTextContent('兩次輸入的新密碼不一致。')
    expect(form.getByLabelText('確認新密碼')).toBeInvalid()
    expect(form.getByLabelText('確認新密碼')).toHaveAccessibleDescription('兩次輸入的新密碼不一致。')
    expect(called).toBe(false)
  })

  it.each([
    [400, 'invalid_current_password', '目前密碼不正確。'],
    [400, 'invalid_new_password', '新密碼長度需介於 8 到 128 個字元。'],
    [400, 'password_unchanged', '新密碼不能與目前密碼相同。'],
    [429, 'too_many_attempts', '嘗試次數過多，請 15 分鐘後再試。'],
    [403, 'demo_account', '示範帳號的密碼不能更改。'],
  ])('shows localized backend error for %i %s, keeps typed input, and resets on Escape', async (status, code, text) => {
    server.use(http.post('/api/auth/change-password', () => apiError(status, code)))
    await openStaff({ admin: true })
    const form = await fillPasswordDialog('wrong-pass-1', 'new-pass-456', 'new-pass-456')
    expect(await form.findByRole('alert')).toHaveTextContent(text)
    await waitFor(() => expect(within(dialogForm()).getByLabelText('新密碼')).toHaveValue('new-pass-456'))

    await userEvent.keyboard('{Escape}')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    const reopened = await openDialog()
    expect(reopened.getByLabelText('目前密碼')).toHaveValue('')
    expect(reopened.queryByRole('alert')).not.toBeInTheDocument()
  })

  it.each<[string, Partial<Roles>]>([
    ['a teacher', { teacher: true }],
    ['an admin-only account', { admin: true }],
  ])('explains in security settings that %s without a built-in password cannot change it here', async (_label, roles) => {
    await openStaff(roles, { can_change_password: false })
    expect(within(securitySection()).getByText('這個帳號不能在這裡更改密碼。')).toBeInTheDocument()
    expect(within(staffCard()).getByRole('button', { name: '編輯顯示名稱' })).toBeInTheDocument()
    expect(within(staffCard()).getByText('user@example.com')).toBeInTheDocument()
    noChangeButton()
    expect(screen.queryByLabelText('目前密碼')).not.toBeInTheDocument()
    expect(within(securitySection()).queryByRole('alert')).not.toBeInTheDocument()
    expect(screen.queryAllByRole('alert').map((el) => el.textContent)).toEqual([''])
  })

  it.each([
    ['English', 'en', 'This account cannot change its password here.'],
    ['Spanish', 'es', 'Esta cuenta no puede cambiar su contraseña aquí.'],
  ] as const)('explains password unavailability in %s too', async (_name, lang, text) => {
    mockMe(makeMe({ teacher: true }, { can_change_password: false, language: lang }))
    renderApp(null, { route: '/account', lang })
    expect(await screen.findByText(text)).toBeInTheDocument()
  })

  it('shows only the "not enabled yet" page to an account without a role', async () => {
    mockMe(makeMe({}, { email: 'outsider@example.com' }))
    renderApp(null, { route: '/account' })
    expect(await screen.findByRole('heading', { name: '尚未開通' })).toBeInTheDocument()
    expect(screen.queryByLabelText('目前密碼')).not.toBeInTheDocument()
  })

  it('sends anonymous visitors to the login page', async () => {
    mockMe(null)
    renderApp(null, { route: '/account' })
    expect(await screen.findByRole('button', { name: '登入' })).toBeInTheDocument()
    expect(screen.queryByLabelText('目前密碼')).not.toBeInTheDocument()
  })

  it('is not in the navigation list for teachers: it is reached from the account menu at the top right', async () => {
    await openStaff({ teacher: true })
    const nav = screen.getByRole('navigation', { name: '主導覽' })
    expect(within(nav).queryByRole('link', { name: '帳號' })).not.toBeInTheDocument()
  })

  it('does not ask for the dashboard data when a teacher or an admin opens the page', async () => {
    let asked = 0
    server.use(
      http.get('/api/dashboard/me', () => {
        asked += 1
        return HttpResponse.json(emptyDashboard)
      }),
    )
    for (const roles of [{ teacher: true }, { admin: true }] as Partial<Roles>[]) {
      const view = (mockMe(makeMe(roles)), renderApp(null, { route: '/account' }))
      await screen.findByRole('heading', { level: 1, name: '帳號' })
      await screen.findByRole('button', { name: '更改密碼' })
      view.unmount()
    }
    expect(asked).toBe(0)
  })
})

describe('the avatar account menu at the top right', () => {
  it.each<[string, Partial<Roles>]>([
    ['a teacher', { teacher: true }],
    ['an admin-only account', { admin: true }],
    ['a teacher who is also an admin', { teacher: true, admin: true }],
  ])('links %s with a built-in password to /account from the account menu', async (_label, roles) => {
    await openStaff(roles)
    const trigger = within(screen.getByRole('banner')).getByRole('button', { name: 'Test User' })
    expect(trigger).toHaveTextContent('T')
    await userEvent.click(trigger)
    expect(screen.getByRole('link', { name: '個人設定' })).toHaveAttribute('href', '/account')
  })

  it.each<[string, Partial<Roles>]>([
    ['a teacher', { teacher: true }],
    ['an admin-only account', { admin: true }],
  ])('does not link account settings for %s when the account cannot change its password', async (_label, roles) => {
    await openStaff(roles, { can_change_password: false })
    const trigger = within(screen.getByRole('banner')).getByRole('button', { name: 'Test User' })
    await userEvent.click(trigger)
    expect(screen.queryByRole('link', { name: '個人設定' })).not.toBeInTheDocument()
  })

  it.each<[string, Partial<Roles>]>([
    ['a student', { student: true }],
    ['a student who is also a teacher', { student: true, teacher: true }],
  ])('reaches /account via the student legend (VI 個人檔案) for %s', async (_label, roles) => {
    mockDashboard()
    mockMe(makeMe(roles))
    renderApp(null, { route: '/account' })
    await screen.findByRole('heading', { level: 1, name: '個人檔案' })
    const nav = screen.getByRole('navigation', { name: '主導覽' })
    expect(within(nav).getByRole('link', { name: /個人檔案/ })).toHaveAttribute('href', '/account')
  })

  it('keeps /account reachable for a student even without a built-in password', async () => {
    await openStudent({ can_change_password: false })
    const nav = screen.getByRole('navigation', { name: '主導覽' })
    expect(within(nav).getByRole('link', { name: /個人檔案/ })).toHaveAttribute('href', '/account')
  })
})

describe('the profile page for students (F-41.17 three tabs)', () => {
  const recent = [
    {
      conversation_id: '11111111-1111-4111-8111-111111111111',
      title: '電車難題',
      title_pending: false,
      claim: '不應該扳動',
      stance: '義務論',
      turn_count: 4,
      ended_at: '2026-11-10T08:00:00Z',
    },
  ]

  it('renders three tabs under 個人檔案 and defaults to the profile card', async () => {
    await openStudent(
      {},
      {
        total_conversations: 5,
        completed: 2,
        total_turns: 17,
        in_progress: 3,
        conversations_30d: 4,
        conversations_7d: 2,
        points_earned: 150,
        recent,
      },
      85,
    )
    const tablist = screen.getByRole('tablist', { name: '個人檔案分頁' })
    expect(within(tablist).getByRole('tab', { name: '個人檔案', selected: true })).toBeInTheDocument()
    expect(within(tablist).getByRole('tab', { name: '統計資料', selected: false })).toBeInTheDocument()
    expect(within(tablist).getByRole('tab', { name: '隱私設定', selected: false })).toBeInTheDocument()

    expect(screen.getByRole('region', { name: '個人檔案' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '編輯顯示名稱' })).toBeInTheDocument()
    const security = screen.getByRole('region', { name: '安全設定' })
    expect(within(security).getByRole('heading', { name: 'Google 帳號' })).toBeInTheDocument()
    expect(within(security).getByRole('button', { name: '更改密碼' })).toBeInTheDocument()
    expect(screen.queryByLabelText('目前密碼')).not.toBeInTheDocument()
    expect(screen.queryByRole('heading', { level: 1, name: '我的儀表板' })).not.toBeInTheDocument()
  })

  it('switches to 統計資料 tab and shows stats, points, recent discussions with 查看總結, and privacy note', async () => {
    await openStudent(
      {},
      {
        total_conversations: 5,
        completed: 2,
        total_turns: 17,
        in_progress: 3,
        conversations_30d: 4,
        conversations_7d: 2,
        points_earned: 150,
        recent,
      },
      85,
    )
    await userEvent.click(screen.getByRole('tab', { name: '統計資料' }))

    expect(await screen.findByText('已完成的討論')).toBeInTheDocument()
    expect(screen.getByText('2')).toBeInTheDocument()
    expect(screen.getByText('進行中的討論')).toBeInTheDocument()
    expect(screen.getByText('3')).toBeInTheDocument()
    expect(screen.getByText('對話總數')).toBeInTheDocument()
    expect(screen.getByText('5')).toBeInTheDocument()
    expect(screen.getByText('含個人練習')).toBeInTheDocument()
    expect(screen.getByText('5 場')).toBeInTheDocument()
    const points = screen.getByRole('region', { name: '點數與成就' })
    expect(within(points).getByText('85')).toBeInTheDocument()
    expect(screen.queryByText(/待確認/)).not.toBeInTheDocument()

    expect(screen.getByText('電車難題')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /查看總結/ })).toHaveAttribute(
      'href',
      '/conversations/11111111-1111-4111-8111-111111111111',
    )
    await userEvent.click(screen.getByRole('button', { name: '說明' }))
    expect((await screen.findAllByText('統計只有你自己看得到。')).length).toBeGreaterThan(0)
  })

  it('shows a retryable Vedute Alert when dashboard stats fail to load without hiding other tabs', async () => {
    server.use(
      http.get('/api/dashboard/me', () => apiError(500, 'internal')),
      http.get('/api/points', () => HttpResponse.json({ balance: 0 })),
    )
    mockMe(makeMe({ student: true }))
    renderApp(null, { route: '/account' })
    await screen.findByRole('heading', { level: 1, name: '個人檔案' })

    await userEvent.click(screen.getByRole('tab', { name: '統計資料' }))
    expect(await screen.findByRole('alert')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '重試' })).toBeInTheDocument()
  })

  it('switches to 隱私設定 tab and shows disabled planned switches, locked switches, and preview card', async () => {
    await openStudent({ display_name: '蘇格拉底學生' })
    await userEvent.click(screen.getByRole('tab', { name: '隱私設定' }))

    expect(screen.queryByText(/規則待確認/)).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '說明' }))
    expect((await screen.findAllByText('公開功能還沒開放，目前所有資料只有你自己看得到。')).length).toBeGreaterThan(0)
    expect(screen.getAllByText(/已產生的邏輯樹。個人練習和進行中的對話不開放/).length).toBeGreaterThan(0)
    await userEvent.keyboard('{Escape}')

    const displayNameSwitch = screen.getByRole('switch', { name: '顯示名稱' })
    const avatarSwitch = screen.getByRole('switch', { name: '角色外觀' })
    expect(displayNameSwitch).toBeDisabled()
    expect(displayNameSwitch).not.toBeChecked()
    expect(avatarSwitch).toBeDisabled()
    expect(avatarSwitch).not.toBeChecked()
    expect(screen.getAllByText('新功能，敬請期待')).toHaveLength(2)

    for (const label of ['電子郵件', '統計資料', '對話內容', '學習總結']) {
      const sw = screen.getByRole('switch', { name: label })
      expect(sw).toBeDisabled()
      expect(sw).not.toBeChecked()
      expect(sw).toHaveAttribute('data-locked', 'true')
    }
    expect(screen.getAllByText('永不公開')).toHaveLength(2)
    expect(screen.getByText('永不公開（授課教師依規則可看已結束活動）')).toBeInTheDocument()
    expect(screen.getByText('永不公開（授課教師可看）')).toBeInTheDocument()

    const previewHeading = screen.getByRole('heading', { name: '同學看到的樣子（預覽）' })
    const previewCard = previewHeading.closest('section') as HTMLElement
    expect(within(previewCard).getByText('蘇格拉底學生')).toBeInTheDocument()
  })

  it('never shows the email in the classmate preview when no display name is set', async () => {
    await openStudent({ display_name: null, email: 'student@example.com' })
    await userEvent.click(screen.getByRole('tab', { name: '隱私設定' }))

    const previewCard = screen.getByRole('heading', { name: '同學看到的樣子（預覽）' }).closest('section') as HTMLElement
    expect(within(previewCard).getByText('尚未設定顯示名稱')).toBeInTheDocument()
    expect(within(previewCard).queryByText(/student@example\.com/)).not.toBeInTheDocument()
  })

  it('keeps the other content and explains, in the security settings, why a student cannot change the password', async () => {
    await openStudent({ can_change_password: false })
    expect(screen.getByRole('button', { name: '編輯顯示名稱' })).toBeInTheDocument()
    noChangeButton()
    expect(within(screen.getByRole('region', { name: '安全設定' })).getByText('這個帳號不能在這裡更改密碼。')).toBeInTheDocument()
    expect(screen.queryAllByRole('alert').map((el) => el.textContent)).toEqual([''])
  })

  it('explains it to a student who is also a teacher, too', async () => {
    mockDashboard()
    mockMe(makeMe({ student: true, teacher: true }, { can_change_password: false }))
    renderApp(null, { route: '/account' })
    await screen.findByRole('heading', { level: 1, name: '個人檔案' })
    expect(screen.getAllByText('這個帳號不能在這裡更改密碼。')).toHaveLength(1)
  })

  it('opens the tab named in ?tab= and keeps the URL in step when switching tabs', async () => {
    mockDashboard()
    mockMe(makeMe({ student: true }))
    renderApp(null, { route: '/account?tab=privacy' })
    expect(await screen.findByRole('tab', { name: '隱私設定', selected: true })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('tab', { name: '統計資料' }))
    expect(screen.getByRole('tab', { name: '統計資料', selected: true })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('tab', { name: '個人檔案' }))
    expect(screen.getByRole('tab', { name: '個人檔案', selected: true })).toBeInTheDocument()
  })

  it('reaches /account via VI 個人檔案 in the sidebar without old 帳號 or 我的儀表板 links', async () => {
    await openStudent()
    const nav = screen.getByRole('navigation', { name: '主導覽' })
    expect(within(nav).queryByRole('link', { name: '帳號' })).not.toBeInTheDocument()
    expect(within(nav).queryByRole('link', { name: '我的儀表板' })).not.toBeInTheDocument()
    expect(within(nav).getByRole('link', { name: /個人檔案/ })).toHaveAttribute('href', '/account')
  })
})

describe('the avatar (#865)', () => {
  const wearing = (changes: object) => http.get('/api/outfits', () => HttpResponse.json([1, 2, 3].map((number) => (
    { number, active: number === 2, clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null, ...(number === 2 && changes) }
  ))))
  const layers = (root: HTMLElement) => [...root.querySelectorAll('[data-slot="avatar"] img')].map((img) => img.getAttribute('src')!.replace(/.*\/|\.webp.*/g, ''))
  const account = (name = 'Test User') => within(screen.getByRole('banner')).getByRole('button', { name })
  const profile = () => screen.getByRole('region', { name: '個人檔案' })

  it('shows the outfit in use in the topbar, the profile and the preview, with unchanged names', async () => {
    server.use(wearing({ clothes: 'top_06', accessory: 'round', hat: 'straw_hat' }))
    await openStudent()
    const worn = ['figure', 'top_06', 'round', 'straw_hat']
    await waitFor(() => expect(layers(account())).toEqual(worn))
    // One for desktop and one for smaller screens.
    expect(layers(profile())).toEqual([...worn, ...worn])
    expect(within(profile()).queryByRole('img')).not.toBeInTheDocument()

    await userEvent.click(screen.getByRole('tab', { name: '隱私設定' }))
    expect(layers(screen.getByRole('region', { name: '同學看到的樣子（預覽）' }))).toEqual(worn)
  })

  it('leaves out parts this version does not know and dresses an empty slot in the plain shirt', async () => {
    server.use(wearing({ clothes: null, hat: 'hat_of_the_future' }))
    await openStudent()
    await waitFor(() => expect(layers(account())).toEqual(['figure', 'no_clothes']))
  })

  it('waits without showing the letter', async () => {
    server.use(http.get('/api/outfits', () => new Promise<never>(() => {})))
    await openStudent()
    expect(account().querySelector('[data-slot="avatar"] .vedute-skeleton')).toBeInTheDocument()
    expect(account().querySelector('[data-slot="avatar"]')).toHaveTextContent('')
  })

  it('shows the letter when the outfit cannot be read', async () => {
    server.use(http.get('/api/outfits', () => apiError(500, 'internal')))
    await openStudent()
    await waitFor(() => expect(account().querySelector('[data-slot="avatar"]')).toHaveTextContent('T'))
    expect(layers(profile())).toEqual([])
  })

  it('shows the letter when a picture cannot be loaded', async () => {
    await openStudent()
    await waitFor(() => expect(layers(account())).toEqual(['figure', 'robe_classic']))
    fireEvent.error(account().querySelector('[data-slot="avatar"] img')!)
    expect(account().querySelector('[data-slot="avatar"]')).toHaveTextContent('T')
  })

  it.each<[string, Partial<Roles>]>([['a teacher', { teacher: true }], ['an admin', { admin: true }]])(
    'shows the letter for %s and does not ask for outfits', async (_label, roles) => {
      let asked = 0
      server.use(http.get('/api/outfits', () => { asked++; return apiError(403, 'forbidden') }))
      await openStaff(roles)
      expect(account().querySelector('[data-slot="avatar"]')).toHaveTextContent('T')
      expect(layers(document.body)).toEqual([])
      expect(asked).toBe(0)
    })
})
