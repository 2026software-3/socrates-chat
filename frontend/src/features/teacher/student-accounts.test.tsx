import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { RosterPage } from '@/features/teacher/roster-page'
import { classroom, mockClassrooms, renderTeacherPage, ROOM_A, student } from '@/features/teacher/test-helpers'
import { apiError, makeMe, mockMe, pageOf, renderApp } from '@/test/render'
import { server } from '@/test/server'

const email = 'synthetic-roster@example.test'
const name = '合成學生甲'
const classroomName = '合成教室'
const rosterUrl = `/api/classrooms/${ROOM_A}/students`
const registered = student(email, { display_name: name })
const noEmail = student(null, {
  id: '22222222-2222-4222-8222-222222222222',
  student_number: '11234567B',
  disabled: true,
})

function mockRoster({ archived = false } = {}) {
  mockClassrooms([{ ...classroom(ROOM_A, classroomName), is_archived: archived }])
  server.use(http.get(rosterUrl, () => pageOf([registered, noEmail], null, { total: 42 })))
}

describe('E71 standalone student accounts', () => {
  it('renders a Vedute roster list with named and fallback entries, real status and server total', async () => {
    mockRoster()
    mockMe(makeMe({ teacher: true }))
    renderApp(null, { route: '/teacher/roster' })
    expect(await screen.findByRole('heading', { name: '學生帳號管理' })).toBeInTheDocument()
    expect(await screen.findByText(email)).toBeInTheDocument()
    expect(screen.getByText('學生人數：42')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: `${classroomName} 的學生名單` })).toBeInTheDocument()

    const list = screen.queryByRole('list', { name: '學生帳號管理' })
    expect(list).toBeInTheDocument()
    const rows = within(list!).getAllByRole('listitem')
    expect(rows).toHaveLength(2)
    expect(screen.queryByRole('table')).not.toBeInTheDocument()
    expect(within(rows[0]!).getByRole('link', { name })).toHaveAttribute(
      'href', `/teacher/classrooms/${ROOM_A}/students/${registered.id}`,
    )
    expect(within(rows[0]!).getByText(email)).toBeInTheDocument()
    expect(within(rows[0]!).getByText(registered.student_number)).toBeInTheDocument()
    expect(within(rows[0]!).getByText('使用中')).toHaveClass('vedute-status-chip')
    expect(within(rows[1]!).getByRole('link', { name: noEmail.student_number })).toBeInTheDocument()
    expect(within(rows[1]!).getByText('已停用')).toHaveClass('vedute-status-chip')
  })

  it('opens a teacher-only action menu and retains the row when the backend refuses deletion', async () => {
    mockRoster()
    const deletes: unknown[] = []
    // A visible student may also belong to a classroom owned by another teacher.
    server.use(http.delete(`/api/students/${registered.id}`, async ({ request }) => {
      deletes.push(await request.json())
      return apiError(404, 'not_found')
    }))
    renderTeacherPage(<RosterPage />)
    await screen.findByText(email)
    const more = screen.queryByRole('button', { name: `${name}的更多操作` })
    expect(more).toHaveAttribute('data-vedute-variant', 'icon')
    expect(more).toHaveTextContent(/^$/)
    await userEvent.click(more!)
    const menu = await screen.findByRole('menu')
    expect(within(menu).getByRole('menuitem', { name: '移除' })).toBeInTheDocument()
    expect(within(menu).getByRole('menuitem', { name: '刪除帳號' })).toBeInTheDocument()
    expect(within(menu).queryByRole('menuitem', { name: /停用|復原|重設密碼/ })).not.toBeInTheDocument()
    await userEvent.click(within(menu).getByRole('menuitem', { name: '刪除帳號' }))
    const dialog = await screen.findByRole('alertdialog')
    await userEvent.type(within(dialog).getByLabelText(/請輸入學生學號/), registered.student_number)
    await userEvent.click(within(dialog).getByRole('button', { name: '永久刪除' }))
    await waitFor(() => expect(dialog).not.toBeInTheDocument())
    expect(await screen.findByRole('alert')).toHaveTextContent('找不到資料。')
    expect(await screen.findByText(email)).toBeInTheDocument()
    expect(screen.queryByText('學生帳號已刪除。')).not.toBeInTheDocument()
    expect(deletes).toEqual([{ confirm_student_number: registered.student_number }])
  })

  it('guards the admin route and exposes administrator actions only after authorized entry', async () => {
    mockRoster()
    const reads: string[] = []
    server.use(http.get(rosterUrl, ({ request }) => {
      reads.push(request.url)
      return pageOf([registered, noEmail], null, { total: 2 })
    }))
    mockMe(makeMe({ student: true }))
    const denied = renderApp(null, { route: '/admin/roster' })
    expect(await screen.findByRole('heading', { name: '你沒有權限執行這個操作。' })).toBeInTheDocument()
    expect(reads).toEqual([])
    denied.unmount()

    mockMe(makeMe({ admin: true }))
    renderApp(null, { route: '/admin/roster' })
    await screen.findByText(email)
    const more = screen.queryByRole('button', { name: `${name}的更多操作` })
    expect(more).toBeInTheDocument()
    await userEvent.click(more!)
    const menu = await screen.findByRole('menu')
    expect(within(menu).getByRole('menuitem', { name: '重設密碼' })).toBeInTheDocument()
    expect(within(menu).getByRole('menuitem', { name: '停用' })).toBeInTheDocument()
    expect(within(menu).queryByRole('menuitem', { name: '復原' })).not.toBeInTheDocument()
    await userEvent.keyboard('{Escape}')
    await userEvent.click(screen.getByRole('button', { name: `${noEmail.student_number}的更多操作` }))
    expect(await screen.findByRole('menuitem', { name: '復原' })).toBeInTheDocument()
  })

  it('uses a Vedute skeleton region while the first roster request is pending', async () => {
    mockClassrooms([classroom(ROOM_A, classroomName)])
    let finishRead!: () => void
    const pending = new Promise<void>((resolve) => { finishRead = resolve })
    server.use(http.get(rosterUrl, async () => {
      await pending
      return pageOf([registered], null, { total: 1 })
    }))
    const { container } = renderTeacherPage(<RosterPage />)
    try {
      await screen.findByRole('heading', { name: `${classroomName} 的學生名單` })
      expect(screen.getByRole('status')).toHaveTextContent(/載入/)
      const skeleton = container.querySelector('[aria-busy="true"] .vedute-skeleton')
      expect(skeleton).toBeInTheDocument()
    } finally {
      finishRead()
      await screen.findByText(email)
    }
  })

  it('uses a Vedute alert for the first roster read error and retries the same classroom', async () => {
    mockRoster()
    server.use(http.get(rosterUrl, () => apiError(500, 'internal')))
    renderTeacherPage(<RosterPage />)
    const message = await screen.findByText('系統發生錯誤，請稍後再試。')
    expect(message.closest('[role="alert"]')).toHaveAttribute('data-kind', 'error')
    mockRoster()
    await userEvent.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText(email)).toBeInTheDocument()
  })

  it('opens the existing import form from the standalone add-student entry', async () => {
    mockRoster()
    renderTeacherPage(<RosterPage />)
    await screen.findByText(email)
    const add = screen.queryByRole('button', { name: /新增學生/ })
    expect(add).toBeInTheDocument()
    await userEvent.click(add!)
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByLabelText('名單（姓名,學號）')).toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: '匯入' })).toBeInTheDocument()
  })

  it('keeps archived classroom import and removal unavailable in the standalone layout', async () => {
    mockRoster({ archived: true })
    renderTeacherPage(<RosterPage />)
    await screen.findByText(email)
    expect(screen.queryByRole('button', { name: /新增學生/ })).not.toBeInTheDocument()
    const more = screen.queryByRole('button', { name: `${name}的更多操作` })
    expect(more).toBeInTheDocument()
    await userEvent.click(more!)
    const remove = await screen.findByRole('menuitem', { name: '移除' })
    expect(remove).toHaveAttribute('aria-disabled', 'true')
  })

  it('removes the Google link only when the administrator ticks the option for that reset', async () => {
    mockRoster()
    const sent: unknown[] = []
    server.use(http.post('/api/admin/users/reset-password', async ({ request }) => {
      sent.push(await request.json())
      return HttpResponse.json({ email: null, temporary_password: 'SYNTHETIC5678' })
    }))
    const user = userEvent.setup()
    renderTeacherPage(<RosterPage />, 'zh-TW', { admin: true })
    await screen.findByText(email)
    await user.click(screen.getByRole('button', { name: `${name}的更多操作` }))
    await user.click(await screen.findByRole('menuitem', { name: '重設密碼' }))
    const option = await screen.findByRole('checkbox', { name: /一併取消 Google 帳號連結/ })
    expect(option).not.toBeChecked()
    await user.click(option)
    await user.click(screen.getByRole('button', { name: '重設密碼' }))
    expect(await screen.findByLabelText('臨時密碼')).toHaveValue('SYNTHETIC5678')
    expect(sent).toEqual([{ email, unlink_google: true }])
    await user.click(screen.getByRole('button', { name: '我已記下，關閉' }))
    await user.click(screen.getByRole('button', { name: `${name}的更多操作` }))
    await user.click(await screen.findByRole('menuitem', { name: '重設密碼' }))
    expect(await screen.findByRole('checkbox')).not.toBeChecked()
  })

  it('copies the reset result once and clears it on close without claiming email delivery', async () => {
    mockRoster()
    const sent: unknown[] = []
    const password = 'SYNTHETIC5678'
    server.use(http.post('/api/admin/users/reset-password', async ({ request }) => {
      sent.push(await request.json())
      return HttpResponse.json({ email, temporary_password: password })
    }))
    const user = userEvent.setup()
    renderTeacherPage(<RosterPage />, 'zh-TW', { admin: true })
    await screen.findByText(email)
    const more = screen.queryByRole('button', { name: `${name}的更多操作` })
    expect(more).toBeInTheDocument()
    await user.click(more!)
    await user.click(await screen.findByRole('menuitem', { name: '重設密碼' }))
    const confirmation = await screen.findByRole('alertdialog')
    expect(within(confirmation).queryByLabelText('臨時密碼')).not.toBeInTheDocument()
    await user.click(within(confirmation).getByRole('button', { name: '重設密碼' }))
    expect(await screen.findByLabelText('臨時密碼')).toHaveValue(password)
    expect(sent).toEqual([{ email }])
    const result = screen.getByRole('alertdialog')
    expect(result).not.toHaveTextContent(/已寄送|寄送成功/)
    await user.click(within(result).getByRole('button', { name: '複製' }))
    expect(await navigator.clipboard.readText()).toBe(password)
    await user.click(within(result).getByRole('button', { name: '我已記下，關閉' }))
    await waitFor(() => expect(screen.queryByDisplayValue(password)).not.toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: `${name}的更多操作` }))
    await user.click(await screen.findByRole('menuitem', { name: '重設密碼' }))
    expect(screen.queryByDisplayValue(password)).not.toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })
})
