import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import type { Me } from '@/lib/types'
import { apiError, makeMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

/**
 * 學生個人檔案的第一個頁籤（Figma R04）：個人資料名片（顯示名稱就地編輯）＋安全設定（密碼、Google 帳號）。
 * 全部使用合成資料。
 */

function mockStudent(overrides: Partial<Me> = {}, { patch }: { patch?: (body: { display_name: string }) => Response } = {}) {
  let me = makeMe(
    { student: true },
    {
      display_name: '小明',
      email: 'mine@example.com',
      classrooms: [
        { id: 'room-b', name: '合成 B 班', is_archived: false },
        { id: 'room-a', name: '合成 A 班', is_archived: false },
      ],
      ...overrides,
    },
  )
  const patches: unknown[] = []
  const deletes: unknown[] = []
  server.use(
    http.get('/api/me', () => HttpResponse.json(me)),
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
    http.get('/api/points', () => HttpResponse.json({ balance: 0 })),
    http.patch('/api/me', async ({ request }) => {
      const body = (await request.json()) as { display_name: string }
      patches.push(body)
      if (patch) return patch(body)
      me = { ...me, display_name: body.display_name }
      return HttpResponse.json(me)
    }),
    http.delete('/api/me/google-link', async ({ request }) => {
      deletes.push(await request.json())
      me = { ...me, email: null }
      return new HttpResponse(null, { status: 204 })
    }),
  )
  return { patches, deletes }
}

async function open(route = '/account') {
  renderApp(null, { route })
  return screen.findByRole('region', { name: '個人檔案' })
}

const toastText = () => screen.getAllByRole('status').map((el) => el.textContent).join(' ')

describe('student profile card', () => {
  it('shows the display name, email, role and all enrolled classrooms including archived ones', async () => {
    mockStudent({
      classrooms: [
        { id: 'room-b', name: '合成 B 班', is_archived: true },
        { id: 'room-a', name: '合成 A 班', is_archived: false },
      ],
    })
    const card = await open()
    expect(within(card).getByText('小明')).toBeInTheDocument()
    expect(within(card).getByText('mine@example.com')).toBeInTheDocument()
    expect(within(card).getByText('學生')).toBeInTheDocument()
    expect(within(card).getByText(/合成 A 班/)).toBeInTheDocument()
    expect(within(card).getByText(/合成 B 班/)).toBeInTheDocument()
    expect(within(card).getByText(/已封存/)).toBeInTheDocument()
    await userEvent.click(screen.getAllByRole('button', { name: '說明' })[0]!)
    expect((await screen.findAllByText('個人資料僅教師與本人可見。')).length).toBeGreaterThan(0)
  })

  it('shows an empty message when the student is not enrolled in any classroom', async () => {
    mockStudent({ classrooms: [] })
    const card = await open()
    expect(within(card).getByText('尚未加入任何教室')).toBeInTheDocument()
  })

  it('edits the display name in place and confirms with a toast', async () => {
    const { patches } = mockStudent()
    const card = await open()
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    const input = within(card).getByLabelText('顯示名稱')
    expect(input).toHaveValue('小明')
    await userEvent.clear(input)
    await userEvent.type(input, '  蘇格拉底  ')
    await userEvent.click(within(card).getByRole('button', { name: '儲存' }))

    expect(await within(card).findByText('蘇格拉底')).toBeInTheDocument()
    expect(within(card).queryByLabelText('顯示名稱')).not.toBeInTheDocument()
    expect(patches).toEqual([{ display_name: '蘇格拉底' }])
    expect(toastText()).toContain('顯示名稱已更新為「蘇格拉底」。')
  })

  it('does not save an empty name and says so under the field', async () => {
    const { patches } = mockStudent()
    const card = await open()
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    await userEvent.clear(within(card).getByLabelText('顯示名稱'))
    await userEvent.click(within(card).getByRole('button', { name: '儲存' }))

    expect(within(card).getByText('名稱不可空白，請重新輸入。')).toBeInTheDocument()
    expect(within(card).getByLabelText('顯示名稱')).toHaveAttribute('aria-invalid', 'true')
    expect(patches).toEqual([])
  })

  it('counts Unicode characters like the backend and refuses more than 50', async () => {
    const { patches } = mockStudent()
    const card = await open()
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    const input = within(card).getByLabelText('顯示名稱')
    await userEvent.clear(input)
    await userEvent.type(input, '😀'.repeat(51))
    expect(within(card).getByText('顯示名稱最多 50 個字元，請縮短後再儲存。')).toBeInTheDocument()
    await userEvent.click(within(card).getByRole('button', { name: '儲存' }))
    expect(patches).toEqual([])

    await userEvent.type(input, '{Backspace}{Backspace}')
    expect(within(card).queryByText(/最多 50 個字元/)).not.toBeInTheDocument()
  })

  it('stays in edit mode and keeps what was typed when saving fails', async () => {
    mockStudent({}, { patch: () => apiError(500, 'internal') })
    const card = await open()
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    const input = within(card).getByLabelText('顯示名稱')
    await userEvent.clear(input)
    await userEvent.type(input, '新名字')
    await userEvent.click(within(card).getByRole('button', { name: '儲存' }))

    expect(await screen.findByRole('alert', { name: '' })).toHaveTextContent(/儲存失敗，請稍後再試。/)
    expect(within(card).getByLabelText('顯示名稱')).toHaveValue('新名字')
  })

  it('cancels with ✕ or Escape and keeps the old name', async () => {
    const { patches } = mockStudent()
    const card = await open()
    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    await userEvent.type(within(card).getByLabelText('顯示名稱'), '改了')
    await userEvent.click(within(card).getByRole('button', { name: '取消' }))
    expect(within(card).getByText('小明')).toBeInTheDocument()

    await userEvent.click(within(card).getByRole('button', { name: '編輯顯示名稱' }))
    await userEvent.type(within(card).getByLabelText('顯示名稱'), '{Escape}')
    expect(within(card).queryByLabelText('顯示名稱')).not.toBeInTheDocument()
    expect(patches).toEqual([])
  })

  it('never falls back to the email when there is no display name', async () => {
    mockStudent({ display_name: null })
    const card = await open()
    expect(within(card).getByText('尚未設定顯示名稱')).toBeInTheDocument()
  })
})

describe('student security settings', () => {
  const security = () => screen.getByRole('region', { name: '安全設定' })

  it('opens the password dialog from the security settings', async () => {
    mockStudent()
    await open()
    await userEvent.click(within(security()).getByRole('button', { name: '更改密碼' }))
    expect(await screen.findByRole('dialog', { name: '更改密碼' })).toBeInTheDocument()
  })

  it('offers to link when the student has no email yet', async () => {
    mockStudent({ email: null })
    await open()
    expect(within(security()).getByText('尚未連結 Google 帳號')).toBeInTheDocument()
    expect(within(security()).getByRole('button', { name: '連結 Google 帳號' })).toBeInTheDocument()
    expect(within(security()).queryByRole('button', { name: '取消連結' })).not.toBeInTheDocument()
  })

  it('shows the linked email and lets the student switch to another Google account', async () => {
    mockStudent()
    await open()
    expect(within(security()).getByText('mine@example.com')).toBeInTheDocument()
    expect(within(security()).getByRole('button', { name: '改連結其他 Google 帳號' })).toBeInTheDocument()
  })

  it('asks for the current password before linking and stays in the dialog when it is wrong', async () => {
    mockStudent({ email: null })
    const sent: unknown[] = []
    server.use(
      http.post('/api/auth/google/link', async ({ request }) => {
        sent.push(await request.json())
        return apiError(400, 'invalid_current_password')
      }),
    )
    await open()
    await userEvent.click(within(security()).getByRole('button', { name: '連結 Google 帳號' }))
    const dialog = await screen.findByRole('alertdialog', { name: '連結前先確認密碼' })
    const submit = within(dialog).getByRole('button', { name: '前往 Google' })
    expect(submit).toBeDisabled()
    await userEvent.type(within(dialog).getByLabelText('目前密碼'), 'synthetic-wrong{Enter}')
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('目前密碼不正確。')
    expect(submit).toBeEnabled()
    expect(sent).toEqual([{ current_password: 'synthetic-wrong' }])
  })

  it('explains what unlinking means in a dialog before unlinking, then shows the unlinked state', async () => {
    const { deletes } = mockStudent()
    await open()
    await userEvent.click(within(security()).getByRole('button', { name: '取消連結' }))
    const dialog = await screen.findByRole('alertdialog', { name: '取消連結 Google 帳號？' })
    expect(deletes).toHaveLength(0)
    expect(within(dialog).getByText('mine@example.com')).toBeInTheDocument()
    expect(within(dialog).getByText(/只能用學號和密碼登入/)).toBeInTheDocument()
    expect(within(dialog).getByText('這個信箱會從你的帳號移除。')).toBeInTheDocument()

    const confirm = within(dialog).getByRole('button', { name: '確定取消連結' })
    expect(confirm).toBeDisabled()
    await userEvent.type(within(dialog).getByLabelText('目前密碼'), 'synthetic-password')
    await userEvent.click(confirm)
    expect(await within(security()).findByText('尚未連結 Google 帳號')).toBeInTheDocument()
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    expect(deletes).toEqual([{ current_password: 'synthetic-password' }])
    expect(toastText()).toContain('已取消連結 Google 帳號。')
  })

  it('keeps the link when the student backs out of the dialog', async () => {
    const { deletes } = mockStudent()
    await open()
    await userEvent.click(within(security()).getByRole('button', { name: '取消連結' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '保留連結' }))
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    expect(within(security()).getByText('mine@example.com')).toBeInTheDocument()
    expect(deletes).toHaveLength(0)
  })

  it('offers to change the password first from the unlink dialog', async () => {
    mockStudent()
    await open()
    await userEvent.click(within(security()).getByRole('button', { name: '取消連結' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '先更改密碼' }))
    expect(await screen.findByRole('dialog', { name: '更改密碼' })).toBeInTheDocument()
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
  })

  it('stays in the dialog and shows why when unlinking fails', async () => {
    mockStudent()
    server.use(http.delete('/api/me/google-link', () => apiError(403, 'forbidden')))
    await open()
    await userEvent.click(within(security()).getByRole('button', { name: '取消連結' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.type(within(dialog).getByLabelText('目前密碼'), 'synthetic-password')
    await userEvent.click(within(dialog).getByRole('button', { name: '確定取消連結' }))
    expect(await within(dialog).findByRole('alert')).not.toHaveTextContent(/^$/)
    expect(screen.getByRole('alertdialog')).toBeInTheDocument()
  })

  it.each([
    ['link=ok', 'status', '已連結 Google 帳號。'],
    ['link_error=email_in_use', 'alert', '這個 Google 帳號或信箱已被其他帳號使用，請聯絡教師或管理者。'],
    ['link_error=email_not_verified', 'alert', '你的 Google 電子郵件尚未驗證。'],
    ['link_error=unknown_code', 'alert', '連結失敗，請稍後再試。'],
  ] as const)('reports the result of the Google redirect as a toast (%s)', async (query, role, text) => {
    mockStudent({ email: null })
    await open(`/account?${query}`)
    expect(screen.getAllByRole(role).map((el) => el.textContent)).toContain(text)
  })
})
