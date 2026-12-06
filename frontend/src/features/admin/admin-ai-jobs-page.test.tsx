import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { AdminAiJobsPage, type AdminAiJobsView } from '@/features/admin/admin-ai-jobs-page'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const USER_ID = '11111111-1111-4111-8111-111111111111'
const CLASSROOM_ID = '22222222-2222-4222-8222-222222222222'

const sampleView: AdminAiJobsView = {
  summary: {
    pending: 2,
    stale: 1,
    failed_24h: 3,
    ready_24h: 19,
  },
  items: [
    {
      id: 'job-stale-1',
      kind: 'summary',
      status: 'pending',
      stale: true,
      error_code: null,
      error_target: null,
      user_id: USER_ID,
      classroom_id: CLASSROOM_ID,
      conversation_id: null,
      started_at: '2026-12-03T01:00:00Z',
      finished_at: null,
    },
    {
      id: 'job-fail-2',
      kind: 'argument_tree',
      status: 'failed',
      stale: false,
      error_code: 'ai_unavailable',
      error_target: 'openai',
      user_id: null,
      classroom_id: null,
      conversation_id: null,
      started_at: '2026-12-03T02:00:00Z',
      finished_at: '2026-12-03T02:00:05Z',
    },
  ],
}

function mockAiJobs(respond: (params: URLSearchParams) => Response = () => HttpResponse.json(sampleView)) {
  const queries: URLSearchParams[] = []
  server.use(
    http.get('/api/admin/ai-jobs', ({ request }) => {
      const params = new URL(request.url).searchParams
      queries.push(params)
      return respond(params)
    }),
  )
  return queries
}

describe('AdminAiJobsPage', () => {
  it('displays summary counters, stale job alerts, error codes, and diagnostic links', async () => {
    mockMe(makeMe({ admin: true }))
    mockAiJobs()

    renderApp(<AdminAiJobsPage />, { route: '/admin/ai-jobs' })

    expect(await screen.findByRole('heading', { name: 'AI 任務監控' })).toBeInTheDocument()
    expect(screen.getByText('2')).toBeInTheDocument()
    expect(screen.getByText('1')).toBeInTheDocument()
    expect(screen.getByText('3')).toBeInTheDocument()
    expect(screen.getByText('19')).toBeInTheDocument()

    const table = await screen.findByRole('table', { name: 'AI 任務' })
    expect(within(table).getByText('逾時滯留')).toBeInTheDocument()
    expect(within(table).getByText('ai_unavailable')).toBeInTheDocument()
    expect(within(table).getByRole('link', { name: '查看此帳號的紀錄' })).toHaveAttribute(
      'href',
      `/admin/diagnostics?user_id=${encodeURIComponent(USER_ID)}`,
    )
    expect(within(table).getByRole('link', { name: '查看此教室的紀錄' })).toHaveAttribute(
      'href',
      `/admin/diagnostics?classroom_id=${encodeURIComponent(CLASSROOM_ID)}`,
    )
  })

  it('filters by status and kind and updates URL query parameters', async () => {
    mockMe(makeMe({ admin: true }))
    const queries = mockAiJobs()
    const user = userEvent.setup()

    renderApp(<AdminAiJobsPage />, { route: '/admin/ai-jobs' })
    await screen.findByRole('table', { name: 'AI 任務' })

    await user.click(screen.getByRole('button', { name: '失敗' }))
    await waitFor(() => expect(queries[queries.length - 1]?.get('status')).toBe('failed'))

    await user.type(screen.getByLabelText('任務種類'), 'summary')
    await user.click(screen.getByRole('button', { name: '查詢' }))
    await waitFor(() => expect(queries[queries.length - 1]?.get('kind')).toBe('summary'))
    expect(queries[queries.length - 1]?.get('status')).toBe('failed')
  })

  it('shows empty and retryable error states', async () => {
    mockMe(makeMe({ admin: true }))
    let calls = 0
    mockAiJobs(() =>
      ++calls === 1
        ? apiError(503, 'ai_jobs_unavailable', 'req-jobs-1')
        : HttpResponse.json({ summary: { pending: 0, stale: 0, failed_24h: 0, ready_24h: 0 }, items: [] }),
    )
    const user = userEvent.setup()

    renderApp(<AdminAiJobsPage />, { route: '/admin/ai-jobs' })
    expect(await screen.findByText(/req-jobs-1/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('目前沒有符合條件的 AI 任務。')).toBeInTheDocument()
  })

  it('keeps non-admin accounts out', async () => {
    mockMe(makeMe({ teacher: true }))
    const queries = mockAiJobs()

    renderApp(null, { route: '/admin/ai-jobs' })
    await screen.findByRole('navigation', { name: '主導覽' })
    expect(screen.queryByRole('heading', { name: 'AI 任務監控' })).not.toBeInTheDocument()
    expect(queries).toEqual([])
  })
})
