import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { beforeEach, describe, expect, it } from 'vitest'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

type Row = {
  id: string
  category: string
  description: string
  conversation_id: string | null
  created_at: string
  status: 'open' | 'resolved'
  mail_status: 'pending' | 'sent' | 'failed' | 'skipped'
  submitter_name: string | null
  submitter_role: 'student' | 'teacher'
  classroom_name: string | null
  user_id: string
  classroom_id: string | null
}

const row = (over: Partial<Row> = {}): Row => ({
  id: 'k1',
  category: 'voice',
  description: '語音一直斷線',
  conversation_id: null,
  created_at: '2026-11-12T03:04:05Z',
  status: 'open',
  mail_status: 'sent',
  submitter_name: '王小明',
  submitter_role: 'student',
  classroom_name: null,
  user_id: '33333333-3333-4333-8333-333333333333',
  classroom_id: null,
  ...over,
})

function mockList(rows: Row[], seen: string[] = []) {
  server.use(
    http.get('/api/admin/complaints', ({ request }) => {
      const status = new URL(request.url).searchParams.get('status')
      seen.push(status ?? 'all')
      return HttpResponse.json(status ? rows.filter((r) => r.status === status) : rows)
    }),
  )
}

describe('admin complaints', () => {
  beforeEach(() => {
    mockMe(makeMe({ admin: true }))
    server.use(
      http.get('/api/admin/classrooms', () => HttpResponse.json([])),
      http.get('/api/admin/teachers', () => HttpResponse.json({ emails: [] })),
    )
  })

  it('is reachable from the logs area of an admin-only account', async () => {
    mockList([])
    server.use(
      http.get('/api/admin/diagnostics', () => HttpResponse.json({ items: [], next_cursor: null })),
      http.get('/api/admin/status', () =>
        HttpResponse.json({ service: 'ok', database: 'ok', period: '24h', diagnostics_available: true, statistics: null, recent_errors: [] }),
      ),
    )
    renderApp(null, { route: '/admin' })
    const nav = await screen.findByRole('navigation', { name: '主導覽' })
    await userEvent.click(within(nav).getByRole('link', { name: /執行日誌/ }))
    const subTabs = await screen.findByRole('navigation', { name: '區域分頁' })
    await userEvent.click(within(subTabs).getByRole('link', { name: '客訴' }))
    expect(await screen.findByRole('heading', { name: '客訴' })).toBeInTheDocument()
  })

  it('lists the raw description with submitter, category, role and mail status — no student number or email', async () => {
    mockList([
      row(),
      row({
        id: 'k2',
        category: 'content',
        description: '題目有錯字',
        submitter_name: null,
        submitter_role: 'teacher',
        conversation_id: '22222222-2222-4222-8222-222222222222',
        classroom_name: '哲學 A 班',
        classroom_id: '44444444-4444-4444-8444-444444444444',
        mail_status: 'failed',
        status: 'resolved',
      }),
    ])
    renderApp(null, { route: '/admin/complaints' })
    expect(await screen.findByText('語音一直斷線')).toBeInTheDocument()
    const first = screen.getByText('語音一直斷線').closest('article')!
    expect(within(first).getByText('語音問題')).toBeInTheDocument()
    expect(within(first).getByText(/王小明/)).toBeInTheDocument()
    expect(within(first).getByText('已寄出')).toBeInTheDocument()
    const second = screen.getByText('題目有錯字').closest('article')!
    expect(within(second).getByText('寄信失敗')).toBeInTheDocument()
    expect(within(second).getByText(/哲學 A 班/)).toBeInTheDocument()
    expect(within(second).getByText(/22222222-2222-4222-8222-222222222222/)).toBeInTheDocument()
    expect(within(second).getByText(/教師/)).toBeInTheDocument()
  })

  it('filters by status through the query string', async () => {
    const seen: string[] = []
    mockList([row(), row({ id: 'k2', description: '已處理的', status: 'resolved' })], seen)
    renderApp(null, { route: '/admin/complaints' })
    await screen.findByText('語音一直斷線')
    await userEvent.click(screen.getByRole('button', { name: '已處理' }))
    await waitFor(() => expect(screen.queryByText('語音一直斷線')).not.toBeInTheDocument())
    expect(screen.getByText('已處理的')).toBeInTheDocument()
    expect(seen).toContain('resolved')
  })

  it('marks a complaint as resolved and then reopens it', async () => {
    const rows = [row()]
    mockList(rows)
    const patches: unknown[] = []
    server.use(
      http.patch('/api/admin/complaints/k1', async ({ request }) => {
        const body = (await request.json()) as { status: Row['status'] }
        patches.push(body)
        rows[0] = { ...rows[0]!, status: body.status }
        return HttpResponse.json(rows[0])
      }),
    )
    renderApp(null, { route: '/admin/complaints' })
    await userEvent.click(await screen.findByRole('button', { name: '標為已處理' }))
    await userEvent.click(await screen.findByRole('button', { name: '重新開啟' }))
    expect(patches).toEqual([{ status: 'resolved' }, { status: 'open' }])
  })

  it('offers to resend every mail that was not sent: failed, stuck pending, or skipped before SMTP was set up', async () => {
    mockList([
      row({ id: 'k1', description: '已寄出的', mail_status: 'sent' }),
      row({ id: 'k2', description: '寄失敗的', mail_status: 'failed' }),
      row({ id: 'k3', description: '卡在寄送中的', mail_status: 'pending' }),
      row({ id: 'k4', description: '當時沒設定 SMTP 的', mail_status: 'skipped' }),
    ])
    renderApp(null, { route: '/admin/complaints' })
    await screen.findByText('已寄出的')
    expect(screen.getAllByRole('button', { name: '重寄通知信' })).toHaveLength(3)
    for (const text of ['寄失敗的', '卡在寄送中的', '當時沒設定 SMTP 的']) {
      const card = screen.getByText(text).closest('article')!
      expect(within(card).getByRole('button', { name: '重寄通知信' })).toBeInTheDocument()
    }
    const sent = screen.getByText('已寄出的').closest('article')!
    expect(within(sent).queryByRole('button', { name: '重寄通知信' })).not.toBeInTheDocument()
  })

  it('resends a failed mail and reloads afterwards', async () => {
    const rows = [row({ id: 'k1', mail_status: 'sent' }), row({ id: 'k2', description: '寄失敗的', mail_status: 'failed' })]
    mockList(rows)
    let resent = 0
    server.use(
      http.post('/api/admin/complaints/k2/resend', () => {
        resent += 1
        rows[1] = { ...rows[1]!, mail_status: 'pending' }
        return new HttpResponse(null, { status: 204 })
      }),
    )
    renderApp(null, { route: '/admin/complaints' })
    await screen.findByText('寄失敗的')
    expect(screen.getAllByRole('button', { name: '重寄通知信' })).toHaveLength(1)
    await userEvent.click(screen.getByRole('button', { name: '重寄通知信' }))
    expect(await screen.findByText('寄送中')).toBeInTheDocument()
    expect(resent).toBe(1)
  })

  it('explains skipped mail when SMTP is not configured', async () => {
    mockList([row({ mail_status: 'skipped' })])
    renderApp(null, { route: '/admin/complaints' })
    expect(await screen.findByText('未寄信（尚未設定 SMTP）')).toBeInTheDocument()
  })

  it('shows an empty state', async () => {
    mockList([])
    renderApp(null, { route: '/admin/complaints' })
    expect(await screen.findByText('目前沒有客訴。')).toBeInTheDocument()
  })

  it('shows a retryable error when loading fails', async () => {
    server.use(http.get('/api/admin/complaints', () => apiError(500, 'internal')))
    renderApp(null, { route: '/admin/complaints' })
    expect(await screen.findByRole('button', { name: '重試' })).toBeInTheDocument()
  })

  it('reads status filter from URL and links submitter/classroom to diagnostics', async () => {
    const seen: string[] = []
    mockList(
      [
        row({
          id: 'k9',
          status: 'open',
          user_id: '55555555-5555-4555-8555-555555555555',
          classroom_name: '哲學 A 班',
          classroom_id: '66666666-6666-4666-8666-666666666666',
        }),
        row({ id: 'k10', description: '已結案', status: 'resolved' }),
      ],
      seen,
    )
    renderApp(null, { route: '/admin/complaints?status=open' })
    expect(await screen.findByText('語音一直斷線')).toBeInTheDocument()
    expect(screen.queryByText('已結案')).not.toBeInTheDocument()
    expect(seen).toEqual(['open'])
    expect(screen.getByRole('button', { name: '未處理' })).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('link', { name: '查看帳號診斷' })).toHaveAttribute(
      'href',
      '/admin/diagnostics?user_id=55555555-5555-4555-8555-555555555555',
    )
    expect(screen.getByRole('link', { name: '查看教室診斷' })).toHaveAttribute(
      'href',
      '/admin/diagnostics?classroom_id=66666666-6666-4666-8666-666666666666',
    )
  })

  it('is closed to teachers', async () => {
    mockMe(makeMe({ teacher: true }))
    server.use(http.get('/api/classrooms', () => HttpResponse.json([])))
    renderApp(null, { route: '/admin/complaints' })
    await screen.findByRole('navigation', { name: '主導覽' })
    expect(screen.queryByRole('heading', { name: '客訴' })).not.toBeInTheDocument()
  })
})
