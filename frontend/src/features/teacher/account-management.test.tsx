import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { RosterPage } from '@/features/teacher/roster-page'
import { mockClassrooms, renderTeacherPage, ROOM_A, student } from '@/features/teacher/test-helpers'
import type { StudentRow } from '@/lib/types'
import { apiError, chooseMenuItem, pageOf } from '@/test/render'
import { server } from '@/test/server'

const roster = [
  student('active@example.com', { display_name: 'Ada', completed_conversations: 3 }),
  student('later@example.com', { id: '22222222-2222-4222-8222-222222222222', has_account: false }),
  student('off@example.com', { id: '33333333-3333-4333-8333-333333333333', disabled: true }),
]

function mockStudents(rows: StudentRow[] = roster) {
  mockClassrooms()
  server.use(http.get(`/api/classrooms/${ROOM_A}/students`, () => pageOf(rows, null, { total: rows.length })))
}

describe('student account management', () => {
  it('shows account status and the number of completed conversations', async () => {
    mockStudents()
    renderTeacherPage(<RosterPage />)
    const row = (email: string) => screen.getByText(email).closest('li') as HTMLElement
    await screen.findByText('active@example.com')
    expect(within(row('active@example.com')).getByText('使用中')).toBeInTheDocument()
    expect(within(row('active@example.com')).getByText('Ada')).toBeInTheDocument()
    expect(within(row('active@example.com')).getByText('3 場已完成對話')).toBeInTheDocument()
    expect(within(row('later@example.com')).getByText('尚未登入')).toBeInTheDocument()
    expect(within(row('off@example.com')).getByText('已停用')).toBeInTheDocument()
  })

  it('teachers cannot disable, restore or reset passwords — only admins can', async () => {
    mockStudents()
    renderTeacherPage(<RosterPage />)
    await screen.findByText('active@example.com')
    await userEvent.click(screen.getByRole('button', { name: 'Ada的更多操作' }))
    const menu = await screen.findByRole('menu')
    expect(within(menu).queryByRole('menuitem', { name: /停用|復原|重設密碼/u })).not.toBeInTheDocument()
    expect(within(menu).getByRole('menuitem', { name: '刪除帳號' })).toBeInTheDocument()
  })

  it('an admin disables an account with an optional reason', async () => {
    mockStudents()
    let call: { url: string; body: unknown } | undefined
    server.use(
      http.put('/api/admin/users/:id/status', async ({ request }) => {
        call = { url: new URL(request.url).pathname, body: await request.json() }
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderTeacherPage(<RosterPage />, undefined, { admin: true })
    await screen.findByText('active@example.com')
    await userEvent.click(screen.getByRole('button', { name: 'later@example.com的更多操作' }))
    expect(within(await screen.findByRole('menu')).queryByRole('menuitem', { name: '停用' })).not.toBeInTheDocument()
    await userEvent.keyboard('{Escape}')
    await chooseMenuItem(screen.getByRole('button', { name: 'Ada的更多操作' }), '停用')
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.type(within(dialog).getByLabelText(/原因/u), '測試')
    await userEvent.click(within(dialog).getByRole('button', { name: '停用' }))
    expect(await screen.findByText('帳號已停用。')).toBeInTheDocument()
    expect(call).toEqual({ url: '/api/admin/users/11111111-1111-4111-8111-111111111111/status', body: { disabled: true, reason: '測試' } })
  })

  it('an admin restores a disabled account', async () => {
    mockStudents()
    let url = ''
    let body: unknown
    server.use(
      http.put('/api/admin/users/:id/status', async ({ request }) => {
        url = new URL(request.url).pathname
        body = await request.json()
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderTeacherPage(<RosterPage />, undefined, { admin: true })
    await screen.findByText('off@example.com')
    await chooseMenuItem(screen.getByRole('button', { name: 'off@example.com的更多操作' }), '復原')
    expect(await screen.findByText('帳號已復原。')).toBeInTheDocument()
    expect(url).toBe('/api/admin/users/33333333-3333-4333-8333-333333333333/status')
    expect(body).toEqual({ disabled: false })
  })

  it('shows a translated message when the last admin cannot be disabled', async () => {
    mockStudents()
    server.use(http.put('/api/admin/users/:id/status', () => apiError(409, 'last_admin')))
    renderTeacherPage(<RosterPage />, undefined, { admin: true })
    await screen.findByText('active@example.com')
    await chooseMenuItem(screen.getByRole('button', { name: 'Ada的更多操作' }), '停用')
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: '停用' }))
    expect(await within(dialog).findByText('至少需保留一位啟用中的管理者。')).toBeInTheDocument()
  })

  it('deleting an account requires the student ID', async () => {
    mockStudents()
    let call: { url: string; body: unknown } | undefined
    server.use(
      http.delete('/api/students/:email', async ({ request }) => {
        call = { url: new URL(request.url).pathname, body: await request.json() }
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderTeacherPage(<RosterPage />)
    await screen.findByText('active@example.com')
    await chooseMenuItem(screen.getByRole('button', { name: 'Ada的更多操作' }), '刪除帳號')
    const dialog = await screen.findByRole('alertdialog')
    const confirm = within(dialog).getByRole('button', { name: '永久刪除' })
    expect(confirm).toBeDisabled()
    await userEvent.type(within(dialog).getByLabelText(/請輸入/u), '87654321B')
    expect(confirm).toBeDisabled()
    await userEvent.clear(within(dialog).getByLabelText(/請輸入/u))
    await userEvent.type(within(dialog).getByLabelText(/請輸入/u), '12345678a')
    expect(confirm).toBeEnabled()
    await userEvent.click(confirm)
    expect(await screen.findByText('學生帳號已刪除。')).toBeInTheDocument()
    expect(call).toEqual({
      url: '/api/students/11111111-1111-4111-8111-111111111111',
      body: { confirm_student_number: '12345678a' },
    })
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
  })

  it('cancelling the delete dialog sends nothing', async () => {
    mockStudents()
    let called = false
    server.use(
      http.delete('/api/students/:email', () => {
        called = true
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderTeacherPage(<RosterPage />)
    await screen.findByText('active@example.com')
    await chooseMenuItem(screen.getByRole('button', { name: 'Ada的更多操作' }), '刪除帳號')
    await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: '取消' }))
    expect(called).toBe(false)
  })

  it('allows deleting a student without email using the student ID', async () => {
    mockStudents([student('unused@example.com', { email: null, student_number: '87654321A' })])
    let body: unknown
    server.use(http.delete('/api/students/:id', async ({ request }) => {
      body = await request.json()
      return new HttpResponse(null, { status: 204 })
    }))
    renderTeacherPage(<RosterPage />)
    await chooseMenuItem(await screen.findByRole('button', { name: '87654321A的更多操作' }), '刪除帳號')
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.type(within(dialog).getByLabelText(/請輸入/u), '87654321a')
    await userEvent.click(within(dialog).getByRole('button', { name: '永久刪除' }))
    await waitFor(() => expect(body).toEqual({ confirm_student_number: '87654321a' }))
  })
})
