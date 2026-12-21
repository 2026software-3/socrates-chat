import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import type { TraceDetail, TraceSpan } from '@/features/admin/trace-model'
import { apiError, makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const TRACE_ID = '4bf92f3577b34da6a3ce929d0e0e4736'
const T0 = Date.parse('2026-12-03T00:00:00.000Z')
const at = (ms: number) => new Date(T0 + ms).toISOString()

function span(id: string, parent: string | null, startMs: number, durationMs: number, extra: Partial<TraceSpan> = {}): TraceSpan {
  return {
    span_id: id,
    parent_span_id: parent,
    kind: parent === null ? 'request' : 'component',
    name: id,
    component: null,
    operation: null,
    target: null,
    route: null,
    http_status: null,
    status: 'ok',
    failure_class: null,
    started_at: at(startMs),
    duration_ms: durationMs,
    truncated: false,
    ...extra,
  }
}

const detail: TraceDetail = {
  trace_id: TRACE_ID,
  spans: [
    span('0000000000000001', null, 0, 1200, {
      name: 'POST /api/conversations/{id}/messages',
      route: '/api/conversations/{id}/messages',
      http_status: 500,
      status: 'error',
    }),
    span('0000000000000002', '0000000000000001', 100, 500, {
      name: 'ai.chat',
      component: 'ai',
      operation: 'chat',
      target: 'socrates_chat_backend::openai_client',
    }),
    span('0000000000000003', '0000000000000001', 300, 400, {
      name: 'ai.moderation',
      component: 'ai',
      operation: 'moderate',
      status: 'error',
      failure_class: 'timeout',
    }),
    span('0000000000000004', '0000000000000001', 900, 100, { name: 'db.save' }),
  ],
}

function mockDetail(respond: () => Response) {
  const requested: string[] = []
  server.use(
    http.get('/api/admin/traces/:traceId', ({ params }) => {
      requested.push(String(params.traceId))
      return respond()
    }),
  )
  return requested
}

describe('TraceDetailPage', () => {
  it('draws aligned bars on a shared timeline, indents span headers, and expands metadata details', async () => {
    mockMe(makeMe({ admin: true }))
    mockDetail(() => HttpResponse.json(detail))
    const user = userEvent.setup()

    renderApp(null, { route: `/admin/traces/${TRACE_ID}` })

    const waterfall = await screen.findByRole('list', { name: 'Span 瀑布圖' })
    const items = within(waterfall).getAllByRole('listitem')
    expect(items.map((li) => li.querySelector('span.type-body-strong')?.textContent)).toEqual([
      'POST /api/conversations/{id}/messages',
      'ai.chat',
      'ai.moderation',
      'db.save',
    ])

    expect(screen.getByText('總耗時 1.20 s，共 4 個 span')).toBeInTheDocument()
    expect(screen.getByText('/api/conversations/{id}/messages')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '複製 Trace ID' })).toBeInTheDocument()
    expect(within(items[2]!).getByText('錯誤')).toBeInTheDocument()
    expect(within(items[2]!).getByText('ai · moderate · timeout')).toBeInTheDocument()
    expect(within(items[1]!).getByText('並行')).toBeInTheDocument()
    expect(within(items[2]!).getByText('並行')).toBeInTheDocument()
    expect(within(items[3]!).queryByText('並行')).not.toBeInTheDocument()

    expect(within(items[1]!).getByRole('img', { name: '從 100 ms 開始，耗時 500 ms' })).toBeInTheDocument()
    // Indentation is only on the label header so every SVG bar aligns on the 0%–100% ruler.
    expect(items[0]!.style.paddingLeft).toBe('')
    expect(items[1]!.style.paddingLeft).toBe('')
    expect(within(items[0]!).getByTestId('span-header').style.paddingLeft).toBe('0rem')
    expect(within(items[1]!).getByTestId('span-header').style.paddingLeft).toBe('1.25rem')

    await user.click(within(items[1]!).getByRole('button', { name: '詳情' }))
    expect(within(items[1]!).getByText('socrates_chat_backend::openai_client')).toBeInTheDocument()
    expect(within(items[1]!).getByText('0000000000000002')).toBeInTheDocument()
  })

  it('links back to the list and to the diagnostic events of the same trace', async () => {
    mockMe(makeMe({ admin: true }))
    mockDetail(() => HttpResponse.json(detail))

    renderApp(null, { route: `/admin/traces/${TRACE_ID}` })

    await screen.findByRole('list', { name: 'Span 瀑布圖' })
    expect(screen.getByRole('link', { name: '回到慢請求清單' })).toHaveAttribute('href', '/admin/traces')
    expect(screen.getByRole('link', { name: '相關診斷事件' })).toHaveAttribute(
      'href',
      `/admin/diagnostics?trace_id=${TRACE_ID}`,
    )
  })

  it('says so when the trace was truncated', async () => {
    mockMe(makeMe({ admin: true }))
    mockDetail(() =>
      HttpResponse.json({
        ...detail,
        spans: detail.spans.map((s, i) => (i === 3 ? { ...s, truncated: true } : s)),
      }),
    )

    renderApp(null, { route: `/admin/traces/${TRACE_ID}` })

    expect(await screen.findByText('這條追蹤的 span 太多，只保存了前 100 個，後面的沒有顯示。')).toBeInTheDocument()
  })

  it('explains a missing trace instead of showing a raw error', async () => {
    mockMe(makeMe({ admin: true }))
    mockDetail(() => apiError(404, 'not_found'))

    renderApp(null, { route: `/admin/traces/${TRACE_ID}` })

    expect(await screen.findByText('找不到這條追蹤：可能沒有被取樣保存，或已超過 30 天。')).toBeInTheDocument()
    expect(screen.queryByRole('list', { name: 'Span 瀑布圖' })).not.toBeInTheDocument()
  })

  it('does not even call the API for a malformed trace ID', async () => {
    mockMe(makeMe({ admin: true }))
    const requested = mockDetail(() => HttpResponse.json(detail))

    renderApp(null, { route: '/admin/traces/not-a-trace-id' })

    expect(await screen.findByText('找不到這條追蹤：可能沒有被取樣保存，或已超過 30 天。')).toBeInTheDocument()
    expect(requested).toEqual([])
  })

  it('keeps non-admin accounts out', async () => {
    mockMe(makeMe({ teacher: true }))
    const requested = mockDetail(() => HttpResponse.json(detail))

    renderApp(null, { route: `/admin/traces/${TRACE_ID}` })

    await screen.findByRole('navigation', { name: '主導覽' })
    expect(screen.queryByRole('list', { name: 'Span 瀑布圖' })).not.toBeInTheDocument()
    expect(requested).toEqual([])
  })
})
