import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http } from 'msw'
import { describe, expect, it } from 'vitest'
import { AuditLogsPage, type AuditLogItem } from '@/features/admin/audit-logs-page'
import { apiError, makeMe, mockMe, pageOf, renderApp } from '@/test/render'
import { server } from '@/test/server'

const ACTOR_ID = '11111111-1111-4111-8111-111111111111'

const entry: AuditLogItem = {
  id: '22222222-2222-4222-8222-222222222222',
  created_at: '2026-12-03T03:00:00Z',
  actor_id: ACTOR_ID,
  actor_email: 'admin@example.com',
  actor_name: '系統管理者',
  action: 'system_ai.update',
  target: 'system_ai',
  reason: '更新預設模型',
  item_count: 1,
  old_value: { model: 'gpt-4o-mini' },
  new_value: { model: 'gpt-4.1-mini' },
}

function mockAuditLogs(respond: (params: URLSearchParams) => Response = () => pageOf([entry])) {
  const queries: URLSearchParams[] = []
  server.use(
    http.get('/api/admin/audit-logs', ({ request }) => {
      const params = new URL(request.url).searchParams
      queries.push(params)
      return respond(params)
    }),
  )
  return queries
}

const last = (queries: URLSearchParams[]) => queries[queries.length - 1]

describe('AuditLogsPage', () => {
  it('lists audit log rows, links actor diagnostics, and expands before/after changes', async () => {
    mockMe(makeMe({ admin: true }))
    mockAuditLogs()
    const user = userEvent.setup()

    renderApp(<AuditLogsPage />, { route: '/admin/audit-logs' })

    expect(await screen.findByRole('heading', { name: '稽核紀錄' })).toBeInTheDocument()
    const table = await screen.findByRole('table', { name: '稽核紀錄' })
    expect(within(table).getByText('system_ai.update')).toBeInTheDocument()
    expect(within(table).getByText('系統管理者 (admin@example.com)')).toBeInTheDocument()
    expect(within(table).getByText('更新預設模型')).toBeInTheDocument()
    expect(within(table).getByText('共 1 筆')).toBeInTheDocument()
    expect(within(table).getByRole('link', { name: '查看此帳號的紀錄' })).toHaveAttribute(
      'href',
      `/admin/diagnostics?user_id=${encodeURIComponent(ACTOR_ID)}`,
    )

    await user.click(within(table).getByRole('button', { name: '變更前後' }))
    expect(within(table).getByText(/gpt-4o-mini/)).toBeInTheDocument()
    expect(within(table).getByText(/gpt-4.1-mini/)).toBeInTheDocument()
  })

  it('names direct database access instead of showing its code', async () => {
    mockMe(makeMe({ admin: true }))
    mockAuditLogs(() =>
      pageOf([{ ...entry, action: 'database_accessed', target: 'socrates-ntnu-db-1', old_value: null, new_value: null }]),
    )

    renderApp(<AuditLogsPage />, { route: '/admin/audit-logs' })

    const table = await screen.findByRole('table', { name: '稽核紀錄' })
    expect(within(table).getByTitle('database_accessed')).toHaveTextContent('直接存取資料庫')
    expect(within(table).queryByText('database_accessed')).not.toBeInTheDocument()
  })

  it('sends action, actor ID, and target filters and validates invalid actor UUIDs', async () => {
    mockMe(makeMe({ admin: true }))
    const queries = mockAuditLogs()
    const user = userEvent.setup()

    renderApp(<AuditLogsPage />, { route: '/admin/audit-logs' })
    await screen.findByRole('table', { name: '稽核紀錄' })

    await user.type(screen.getByLabelText('操作人員 ID'), 'not-a-uuid')
    await user.click(screen.getByRole('button', { name: '查詢' }))
    expect(await screen.findByText('操作人員 ID 必須為有效的 UUID。')).toBeInTheDocument()

    await user.clear(screen.getByLabelText('操作人員 ID'))
    await user.type(screen.getByLabelText('操作人員 ID'), ACTOR_ID)
    await user.type(screen.getByLabelText('操作類型'), 'roster.import')
    await user.type(screen.getByLabelText('目標物件'), 'classroom:a')
    await user.click(screen.getByRole('button', { name: '查詢' }))

    await waitFor(() => expect(last(queries)!.get('action')).toBe('roster.import'))
    expect(last(queries)!.get('actor_id')).toBe(ACTOR_ID)
    expect(last(queries)!.get('target')).toBe('classroom:a')
  })

  it('shows empty and retryable error states', async () => {
    mockMe(makeMe({ admin: true }))
    let calls = 0
    mockAuditLogs(() => (++calls === 1 ? apiError(503, 'audit_logs_unavailable', 'req-audit-1') : pageOf([])))
    const user = userEvent.setup()

    renderApp(<AuditLogsPage />, { route: '/admin/audit-logs' })
    expect(await screen.findByText(/req-audit-1/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('目前沒有稽核紀錄。')).toBeInTheDocument()
  })

  it('keeps non-admin accounts out', async () => {
    mockMe(makeMe({ teacher: true }))
    const queries = mockAuditLogs()

    renderApp(null, { route: '/admin/audit-logs' })
    await screen.findByRole('navigation', { name: '主導覽' })
    expect(screen.queryByRole('heading', { name: '稽核紀錄' })).not.toBeInTheDocument()
    expect(queries).toEqual([])
  })
})
