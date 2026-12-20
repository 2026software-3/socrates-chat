import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { TracesPage } from '@/features/admin/traces-page'
import type { TraceSummary } from '@/features/admin/trace-model'
import { apiError, makeMe, mockMe, pageOf, renderApp } from '@/test/render'
import { server } from '@/test/server'

const SLOW_ID = '4bf92f3577b34da6a3ce929d0e0e4736'
const FAST_ID = '0af7651916cd43dd8448eb211c80319c'

const slow: TraceSummary = {
  trace_id: SLOW_ID,
  started_at: '2026-12-03T03:00:00Z',
  route: '/api/conversations/{id}/messages',
  http_status: 500,
  duration_ms: 3200,
  status: 'error',
  span_count: 4,
  truncated: false,
}

const fast: TraceSummary = {
  trace_id: FAST_ID,
  started_at: '2026-12-03T02:00:00Z',
  route: '/api/catalog',
  http_status: 200,
  duration_ms: 2100,
  status: 'ok',
  span_count: 100,
  truncated: true,
}

function mockTraces(respond: (params: URLSearchParams) => Response = () => pageOf([slow, fast])) {
  const queries: URLSearchParams[] = []
  server.use(
    http.get('/api/admin/traces', ({ request }) => {
      const params = new URL(request.url).searchParams
      queries.push(params)
      return respond(params)
    }),
  )
  return queries
}

const last = (queries: URLSearchParams[]) => queries[queries.length - 1]

describe('TracesPage', () => {
  it('lists stored traces with outcome, duration, copy button and a link to each waterfall', async () => {
    mockMe(makeMe({ admin: true }))
    mockTraces()

    renderApp(<TracesPage />, { route: '/admin/traces' })

    expect(await screen.findByRole('heading', { name: '慢請求與追蹤' })).toBeInTheDocument()
    const table = await screen.findByRole('table', { name: '追蹤' })
    const rows = within(table).getAllByRole('row')
    expect(rows).toHaveLength(3)
    expect(within(rows[1]!).getByText('/api/conversations/{id}/messages')).toBeInTheDocument()
    expect(within(rows[1]!).getByText('500')).toBeInTheDocument()
    expect(within(rows[1]!).getByText('3.20 s')).toBeInTheDocument()
    expect(within(rows[1]!).getByRole('button', { name: '複製 Trace ID' })).toBeInTheDocument()
    expect(within(rows[1]!).getByRole('link', { name: '查看瀑布圖' })).toHaveAttribute('href', `/admin/traces/${SLOW_ID}`)
    expect(within(rows[2]!).getByText('2.10 s')).toBeInTheDocument()
    expect(within(rows[2]!).getByText(/已截斷/)).toBeInTheDocument()
  })

  it('sends the route, outcome, min duration, time window and sort filters and keeps them in the URL', async () => {
    mockMe(makeMe({ admin: true }))
    const queries = mockTraces()
    const user = userEvent.setup()

    renderApp(<TracesPage />, { route: '/admin/traces' })
    await screen.findByRole('table', { name: '追蹤' })

    await user.type(screen.getByLabelText('起（含）'), '2026-12-01T00:00')
    await user.type(screen.getByLabelText('迄（不含）'), '2026-12-03T12:00')
    await user.type(screen.getByLabelText('路由'), '/api/catalog')
    await user.selectOptions(screen.getByLabelText('結果'), 'error')
    await user.type(screen.getByLabelText('最短耗時（毫秒）'), '1500')
    await user.selectOptions(screen.getByLabelText('排序'), 'newest')
    await user.click(screen.getByRole('button', { name: '查詢' }))

    await waitFor(() => expect(last(queries)!.get('min_duration_ms')).toBe('1500'))
    expect(last(queries)!.get('route')).toBe('/api/catalog')
    expect(last(queries)!.get('status')).toBe('error')
    expect(last(queries)!.get('sort')).toBe('newest')
    expect(last(queries)!.get('from')).toBe(new Date('2026-12-01T00:00').toISOString())
    expect(last(queries)!.get('to')).toBe(new Date('2026-12-03T12:00').toISOString())
    expect(last(queries)!.get('limit')).toBe('50')
  })

  it('validates a direct trace ID jump and navigates cleanly when valid', async () => {
    mockMe(makeMe({ admin: true }))
    mockTraces()
    server.use(
      http.get(`/api/admin/traces/${SLOW_ID}`, () =>
        HttpResponse.json({ trace_id: SLOW_ID, spans: [] }),
      ),
    )
    const user = userEvent.setup()

    renderApp(null, { route: '/admin/traces' })
    await screen.findByRole('table', { name: '追蹤' })

    await user.type(screen.getByLabelText('依 Trace ID 直達'), 'not-valid')
    await user.click(screen.getByRole('button', { name: '前往追蹤' }))
    expect(await screen.findByText('Trace ID 必須是 32 位小寫十六進位。')).toBeInTheDocument()

    await user.clear(screen.getByLabelText('依 Trace ID 直達'))
    await user.type(screen.getByLabelText('依 Trace ID 直達'), SLOW_ID)
    await user.click(screen.getByRole('button', { name: '前往追蹤' }))
    expect(await screen.findByRole('heading', { name: '追蹤詳情' })).toBeInTheDocument()
  })

  it('starts from the filters in the URL, as linked from the metrics page', async () => {
    mockMe(makeMe({ admin: true }))
    const queries = mockTraces()

    renderApp(<TracesPage />, { route: '/admin/traces?route=%2Fapi%2Fcatalog&sort=newest' })

    await screen.findByRole('table', { name: '追蹤' })
    expect(queries[0]?.get('route')).toBe('/api/catalog')
    expect(queries[0]?.get('sort')).toBe('newest')
    expect(screen.getByLabelText('路由')).toHaveValue('/api/catalog')
    expect(screen.getByLabelText('排序')).toHaveValue('newest')
  })

  it('shows different empty states with and without filters', async () => {
    mockMe(makeMe({ admin: true }))
    mockTraces(() => pageOf([]))

    const first = renderApp(<TracesPage />, { route: '/admin/traces' })
    expect(await screen.findByText('目前沒有保存的追蹤。')).toBeInTheDocument()
    first.unmount()

    renderApp(<TracesPage />, { route: '/admin/traces?status=error' })
    expect(await screen.findByText('沒有符合條件的追蹤。')).toBeInTheDocument()
  })

  it('shows the request ID on a failed load and recovers on retry', async () => {
    mockMe(makeMe({ admin: true }))
    let calls = 0
    mockTraces(() => (++calls === 1 ? apiError(500, 'internal_error', 'req-trace-1') : pageOf([slow])))
    const user = userEvent.setup()

    renderApp(<TracesPage />, { route: '/admin/traces' })

    expect(await screen.findByText(/req-trace-1/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByRole('table', { name: '追蹤' })).toBeInTheDocument()
  })

  it('loads the next page of traces', async () => {
    mockMe(makeMe({ admin: true }))
    const queries = mockTraces((params) =>
      params.get('cursor') ? pageOf([fast]) : pageOf([slow], 'next-cursor'),
    )
    const user = userEvent.setup()

    renderApp(<TracesPage />, { route: '/admin/traces' })
    await screen.findByRole('table', { name: '追蹤' })
    await user.click(screen.getByRole('button', { name: '載入更多' }))

    await waitFor(() => expect(within(screen.getByRole('table', { name: '追蹤' })).getAllByRole('row')).toHaveLength(3))
    expect(last(queries)!.get('cursor')).toBe('next-cursor')
  })
})
