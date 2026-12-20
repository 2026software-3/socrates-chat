import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { delay, http, HttpResponse } from 'msw'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { MetricsPage } from '@/features/admin/metrics-page'
import { makeMe, mockMe, renderApp } from '@/test/render'
import { server } from '@/test/server'

const PROM_CONTENT_TYPE = 'text/plain; version=0.0.4; charset=utf-8'

const SAMPLE_METRICS = [
  '# HELP socrates_build_info Build version information.',
  '# TYPE socrates_build_info gauge',
  'socrates_build_info{version="6fc831d"} 1',
  '# TYPE socrates_process_uptime_seconds gauge',
  'socrates_process_uptime_seconds 7200',
  '# TYPE socrates_maintenance_mode gauge',
  'socrates_maintenance_mode 0',
  '# TYPE socrates_last_cleanup_timestamp_seconds gauge',
  'socrates_last_cleanup_timestamp_seconds 1763773200',
  '# TYPE socrates_db_pool_connections gauge',
  'socrates_db_pool_connections{state="active"} 2',
  'socrates_db_pool_connections{state="idle"} 8',
  'socrates_db_pool_connections{state="max"} 10',
  'socrates_db_pool_connections{state="size"} 10',
  '# TYPE socrates_live_replies_active gauge',
  'socrates_live_replies_active 3',
  '# TYPE socrates_voice_sessions_active gauge',
  'socrates_voice_sessions_active 1',
  '# TYPE socrates_service_up gauge',
  'socrates_service_up{service="asr"} 1',
  'socrates_service_up{service="tts"} 0',
  '# TYPE socrates_http_requests_in_flight gauge',
  'socrates_http_requests_in_flight 4',
  '# TYPE socrates_http_requests_total counter',
  'socrates_http_requests_total{method="GET",route="/api/catalog",status_class="2xx"} 90',
  'socrates_http_requests_total{method="POST",route="/api/conversations/{id}/messages",status_class="5xx"} 2',
  '# TYPE socrates_http_requests_aborted_total counter',
  'socrates_http_requests_aborted_total{method="POST",route="/api/conversations/{id}/messages"} 1',
  '# TYPE socrates_http_request_timeouts_total counter',
  'socrates_http_request_timeouts_total{route="/api/conversations/{id}/messages"} 1',
  '# TYPE socrates_http_request_errors_total counter',
  'socrates_http_request_errors_total{route="/api/conversations/{id}/messages",error_code="ai_unavailable"} 2',
  '# TYPE socrates_http_request_duration_seconds histogram',
  'socrates_http_request_duration_seconds_bucket{method="GET",route="/api/catalog",le="0.1"} 90',
  'socrates_http_request_duration_seconds_bucket{method="GET",route="/api/catalog",le="+Inf"} 90',
  'socrates_http_request_duration_seconds_sum{method="GET",route="/api/catalog"} 4.5',
  'socrates_http_request_duration_seconds_count{method="GET",route="/api/catalog"} 90',
  '# TYPE socrates_ai_requests_total counter',
  'socrates_ai_requests_total{function="chat_reply",outcome="ok"} 19',
  'socrates_ai_requests_total{function="argument_tree",outcome="timeout"} 1',
  '# TYPE socrates_ai_retries_total counter',
  'socrates_ai_retries_total{function="argument_tree"} 2',
  '# TYPE socrates_background_jobs_in_flight gauge',
  'socrates_background_jobs_in_flight{job="summary"} 1',
  '# TYPE socrates_background_jobs_total counter',
  'socrates_background_jobs_total{job="summary",outcome="ok"} 7',
  '# TYPE socrates_service_probes_total counter',
  'socrates_service_probes_total{service="asr",outcome="ok"} 12',
  'socrates_service_probe_duration_seconds_bucket{service="asr",le="0.05"} 10',
  'socrates_service_probe_duration_seconds_bucket{service="asr",le="0.1"} 12',
  'socrates_service_probe_duration_seconds_bucket{service="asr",le="+Inf"} 12',
  '# TYPE socrates_translations_total counter',
  'socrates_translations_total{provider="google",outcome="ok"} 6',
  'socrates_translation_duration_seconds_bucket{provider="google",le="0.2"} 5',
  'socrates_translation_duration_seconds_bucket{provider="google",le="0.4"} 6',
  'socrates_translation_duration_seconds_bucket{provider="google",le="+Inf"} 6',
  '# TYPE socrates_voice_service_requests_total counter',
  'socrates_voice_service_requests_total{kind="asr",outcome="ok"} 40',
  'socrates_voice_service_requests_total{kind="asr",outcome="server_error"} 2',
  'socrates_voice_service_requests_total{kind="tts",outcome="ok"} 120',
  '# TYPE socrates_voice_turn_failures_total counter',
  'socrates_voice_turn_failures_total{reason="asr_failed"} 3',
  '# TYPE socrates_voice_turn_funnel_total counter',
  'socrates_voice_turn_funnel_total{stage="speech_detected"} 40',
  'socrates_voice_turn_funnel_total{stage="too_short"} 2',
  'socrates_voice_turn_funnel_total{stage="asr_requested"} 38',
  'socrates_voice_turn_funnel_total{stage="empty_transcript"} 3',
  'socrates_voice_turn_funnel_total{stage="transcribed"} 35',
  'socrates_voice_turn_funnel_total{stage="delivered"} 34',
  '# TYPE socrates_complaint_mails_total counter',
  'socrates_complaint_mails_total{outcome="sent"} 3',
  '# TYPE socrates_diagnostic_writes_dropped_total counter',
  'socrates_diagnostic_writes_dropped_total{anonymous="false"} 2',
  '# TYPE socrates_trace_spans_dropped_total counter',
  'socrates_trace_spans_dropped_total{reason="hourly_cap"} 4',
  '# TYPE socrates_error_fingerprints_dropped_total counter',
  'socrates_error_fingerprints_dropped_total{reason="bucket_cap"} 5',
].join('\n')

function mockMetrics(respond: () => Response = () => new HttpResponse(SAMPLE_METRICS, { status: 200, headers: { 'content-type': PROM_CONTENT_TYPE } })) {
  let calls = 0
  server.use(
    http.get('/api/admin/metrics', () => {
      calls += 1
      return respond()
    }),
  )
  return () => calls
}

function stubMobileViewport() {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => ({
      matches: !query.includes('min-width: 1024px'),
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    })),
  )
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('MetricsPage', () => {
  it('renders live runtime gauges, HTTP route table, AI functions, jobs, and dependencies', async () => {
    mockMe(makeMe({ admin: true }))
    mockMetrics()

    const { container } = renderApp(<MetricsPage />, { route: '/admin/metrics' })

    expect(await screen.findByRole('heading', { name: '系統指標' })).toBeInTheDocument()
    expect(await screen.findByText('版本 6fc831d')).toBeInTheDocument()
    expect(screen.getByText('已運行 2 小時')).toBeInTheDocument()
    expect(screen.getByText('使用中 2／閒置 8／上限 10')).toBeInTheDocument()
    expect(screen.getByText('asr: 正常')).toBeInTheDocument()
    expect(screen.getByText('tts: 異常')).toBeInTheDocument()

    const table = screen.getByRole('table', { name: '各路由請求統計' })
    const rows = within(table).getAllByRole('row')
    expect(rows).toHaveLength(3)
    expect(within(rows[1]!).getByText('/api/conversations/{id}/messages')).toBeInTheDocument()
    expect(within(rows[2]!).getByText('/api/catalog')).toBeInTheDocument()
    expect(within(rows[2]!).getByText('50 毫秒')).toBeInTheDocument()
    expect(within(rows[1]!).getByRole('link', { name: /^最慢請求/ })).toHaveAttribute(
      'href',
      '/admin/traces?route=%2Fapi%2Fconversations%2F%7Bid%7D%2Fmessages',
    )
    expect(within(rows[2]!).getByRole('link', { name: /^最慢請求/ })).toHaveAttribute(
      'href',
      '/admin/traces?route=%2Fapi%2Fcatalog',
    )

    expect(screen.getByText('ai_unavailable: 2')).toBeInTheDocument()
    expect(within(rows[1]!).getByText(/中途取消 1/)).toBeInTheDocument()

    expect(screen.getByText('對話回覆')).toBeInTheDocument()
    expect(screen.getByText('思考脈絡分析')).toBeInTheDocument()
    expect(screen.getByText('summary')).toBeInTheDocument()

    // 語音辨識／合成節點請求與回合失敗原因（後台可觀測）
    expect(screen.getByText('語音辨識／合成節點請求')).toBeInTheDocument()
    expect(screen.getByText('成功 40／失敗 2')).toBeInTheDocument()
    expect(screen.getByText('成功 120／失敗 0')).toBeInTheDocument()
    expect(screen.getByText('語音回合失敗原因')).toBeInTheDocument()
    expect(screen.getByText('asr_failed')).toBeInTheDocument()

    // 語音漏斗：送到 AI 的比率（34 ÷ 40）與每一關的次數，依漏斗順序
    expect(screen.getByText('語音回合漏斗')).toBeInTheDocument()
    expect(screen.getByTestId('voice-delivery-rate')).toHaveTextContent('85%')
    const funnel = screen.getByText('語音回合漏斗').closest('div')!
    const labels = ['偵測到開口', '太短，沒送辨識', '送去辨識', '辨識無內容', '辨識出文字', '已交給 AI']
    expect(within(funnel).getAllByText(/^(偵測到開口|太短，沒送辨識|送去辨識|辨識無內容|辨識出文字|已交給 AI)$/).map((el) => el.textContent)).toEqual(labels)
    expect(within(funnel).getByText('偵測到開口').nextSibling).toHaveTextContent('40')
    expect(within(funnel).getByText('已交給 AI').nextSibling).toHaveTextContent('34')

    expect(container.textContent).not.toContain('@')
  })

  it('shows a dash instead of a funnel before any voice turn happened', async () => {
    mockMe(makeMe({ admin: true }))
    mockMetrics(
      () =>
        new HttpResponse(
          SAMPLE_METRICS.split('\n')
            .filter((line) => !line.includes('socrates_voice_turn_funnel_total'))
            .join('\n'),
          { status: 200, headers: { 'content-type': PROM_CONTENT_TYPE } },
        ),
    )

    renderApp(<MetricsPage />, { route: '/admin/metrics' })

    const title = await screen.findByText('語音回合漏斗')
    expect(within(title.closest('div')!).getByText('—')).toBeInTheDocument()
    expect(screen.queryByTestId('voice-delivery-rate')).not.toBeInTheDocument()
  })

  it('switches the HTTP route table to cards on mobile/tablet viewports (< 1024px)', async () => {
    stubMobileViewport()
    mockMe(makeMe({ admin: true }))
    mockMetrics()

    renderApp(<MetricsPage />, { route: '/admin/metrics' })

    const list = await screen.findByRole('list', { name: '各路由請求統計' })
    expect(screen.queryByRole('table', { name: '各路由請求統計' })).not.toBeInTheDocument()
    expect(within(list).getByText('/api/catalog')).toBeInTheDocument()
    expect(within(list).getByText('/api/conversations/{id}/messages')).toBeInTheDocument()
    expect(within(list).getAllByRole('link', { name: /^最慢請求/ })).toHaveLength(2)
  })

  it('toggles raw Prometheus exposition text and refreshes on demand', async () => {
    mockMe(makeMe({ admin: true }))
    let calls = 0
    mockMetrics(() => {
      calls += 1
      return new HttpResponse(
        calls === 1 ? SAMPLE_METRICS : SAMPLE_METRICS.replace('socrates_build_info{version="6fc831d"} 1', 'socrates_build_info{version="next999"} 1'),
        { status: 200, headers: { 'content-type': PROM_CONTENT_TYPE } },
      )
    })
    const user = userEvent.setup()

    renderApp(<MetricsPage />, { route: '/admin/metrics' })

    expect(await screen.findByText('版本 6fc831d')).toBeInTheDocument()
    const toggle = screen.getByRole('button', { name: '檢視原始 Prometheus 文字' })
    expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await user.click(toggle)
    expect(screen.getByRole('button', { name: '收合原始 Prometheus 文字' })).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByText(/socrates_http_requests_total/)).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: '重新整理' }))
    await waitFor(() => expect(screen.getByText('版本 next999')).toBeInTheDocument())
    expect(calls).toBe(2)
  })

  it('shows a Vedute skeleton loading state while waiting', async () => {
    mockMe(makeMe({ admin: true }))
    server.use(
      http.get('/api/admin/metrics', async () => {
        await delay('infinite')
        return new HttpResponse('')
      }),
    )

    renderApp(<MetricsPage />, { route: '/admin/metrics' })
    expect(await screen.findByRole('status')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '重新整理中…' })).toBeDisabled()
  })

  it('shows an empty state when no samples are returned', async () => {
    mockMe(makeMe({ admin: true }))
    mockMetrics(() => new HttpResponse('# empty\n', { status: 200, headers: { 'content-type': PROM_CONTENT_TYPE } }))

    renderApp(<MetricsPage />, { route: '/admin/metrics' })
    expect(await screen.findByText('目前尚未收集到指標資料。')).toBeInTheDocument()
  })

  it('shows a recoverable error alert with traceparent when fetching metrics fails and recovers on retry', async () => {
    mockMe(makeMe({ admin: true }))
    const trace = '00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01'
    let calls = 0
    mockMetrics(() => {
      calls += 1
      return calls === 1
        ? HttpResponse.json(
            { error: { code: 'internal', request_id: 'req-trace-1' } },
            { status: 500, headers: { traceparent: trace } },
          )
        : new HttpResponse(SAMPLE_METRICS, { status: 200, headers: { 'content-type': PROM_CONTENT_TYPE } })
    })
    const user = userEvent.setup()

    renderApp(<MetricsPage />, { route: '/admin/metrics' })
    const alert = await screen.findByRole('alert')
    expect(within(alert).getByText(`Traceparent：${trace}`)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '重試' }))
    expect(await screen.findByText('版本 6fc831d')).toBeInTheDocument()
  })

  it('caps large route tables to 20 rows by default and expands on demand', async () => {
    mockMe(makeMe({ admin: true }))
    const lines = ['# TYPE socrates_http_requests_total counter']
    for (let i = 1; i <= 25; i += 1) {
      lines.push(`socrates_http_requests_total{method="GET",route="/api/r${i}",status_class="2xx"} ${30 - i}`)
    }
    mockMetrics(() => new HttpResponse(lines.join('\n'), { status: 200, headers: { 'content-type': PROM_CONTENT_TYPE } }))
    const user = userEvent.setup()

    renderApp(<MetricsPage />, { route: '/admin/metrics' })
    const table = await screen.findByRole('table', { name: '各路由請求統計' })
    expect(within(table).getAllByRole('row')).toHaveLength(21)

    await user.click(screen.getByRole('button', { name: '顯示全部 25 條路由' }))
    expect(within(table).getAllByRole('row')).toHaveLength(26)
    await user.click(screen.getByRole('button', { name: '只顯示前 20 條路由' }))
    expect(within(table).getAllByRole('row')).toHaveLength(21)
  })

  it('shows a Vedute success toast when copying raw metrics succeeds', async () => {
    mockMe(makeMe({ admin: true }))
    mockMetrics()
    const user = userEvent.setup()
    const writeText = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValueOnce(undefined)

    renderApp(<MetricsPage />, { route: '/admin/metrics' })
    await screen.findByText('版本 6fc831d')

    await user.click(screen.getByRole('button', { name: '複製原始文字' }))
    expect(writeText).toHaveBeenCalledWith(SAMPLE_METRICS)
    expect(await screen.findByRole('status')).toHaveTextContent('已複製原始 Prometheus 指標文字。')
    expect(screen.getByRole('button', { name: '已複製' })).toBeInTheDocument()
  })

  it('shows a Vedute error toast when clipboard copy fails', async () => {
    mockMe(makeMe({ admin: true }))
    mockMetrics()
    const user = userEvent.setup()
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValueOnce(new Error('denied'))

    renderApp(<MetricsPage />, { route: '/admin/metrics' })
    await screen.findByText('版本 6fc831d')

    await user.click(screen.getByRole('button', { name: '複製原始文字' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('無法複製到剪貼簿，請手動選取內容。')
  })

  it('filters and sorts routes and shows probe p95, dropped counters, and persisted trend chart', async () => {
    mockMe(makeMe({ admin: true }))
    mockMetrics()
    server.use(
      http.get('/api/admin/health/timeseries', () =>
        HttpResponse.json({
          period_days: 1,
          bucket: 'hour',
          requests_available: true,
          requests: [
            {
              bucket: '2026-12-03T01:00:00Z',
              total: 30,
              status_2xx: 28,
              status_3xx: 0,
              status_4xx: 1,
              status_5xx: 1,
              p95_ms: 250,
            },
          ],
          diagnostics_available: true,
          diagnostic_breakdown: [],
        }),
      ),
    )
    const user = userEvent.setup()

    renderApp(<MetricsPage />, { route: '/admin/metrics' })
    const table = await screen.findByRole('table', { name: '各路由請求統計' })
    expect(within(table).getAllByRole('row')).toHaveLength(3)

    expect(screen.getByText(/p95 85 毫秒/)).toBeInTheDocument()
    expect(screen.getByText(/p95 340 毫秒/)).toBeInTheDocument()
    expect(screen.getByText('追蹤寫入捨棄次數')).toBeInTheDocument()
    const traceDrop = screen.getByText('追蹤寫入捨棄次數').closest('div')!
    expect(within(traceDrop).getByText('4')).toBeInTheDocument()
    expect(screen.getByText('錯誤指紋捨棄次數')).toBeInTheDocument()
    const fpDrop = screen.getByText('錯誤指紋捨棄次數').closest('div')!
    expect(within(fpDrop).getByText('5')).toBeInTheDocument()
    expect(await screen.findByRole('img', { name: '請求與延遲趨勢' })).toBeInTheDocument()

    await user.type(screen.getByLabelText('搜尋路由'), 'catalog')
    expect(within(table).getAllByRole('row')).toHaveLength(2)
    await user.clear(screen.getByLabelText('搜尋路由'))
    await user.selectOptions(screen.getByLabelText('排序'), 'requests')
    const rowsAfterSort = within(table).getAllByRole('row')
    expect(within(rowsAfterSort[1]!).getByText('/api/catalog')).toBeInTheDocument()
  })
})
