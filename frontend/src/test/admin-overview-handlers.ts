import { http, HttpResponse } from 'msw'

/** `busy`：總覽有多件要處理的事；`no-activities`：教室還沒有活動（預設回應）；`participation`：教室的參與概況；`down`：資料庫與 AI 異常；`unreadable`：健康度讀不到、只剩公開健康檢查；`error`：總覽的統計數字讀取失敗。 */
const scenario = () => sessionStorage.getItem('e2e-admin-overview')
const topic = (id: string, title: string, students: number) => ({
  topic_id: id, title, students_participating: students,
})

const NOW = Date.parse('2026-11-02T01:00:00Z')
const SHAPE = [171, 122, 48, 96, 171, 203, 158, 88, 42, 30, 51, 66, 40, 18, 6, 3, 2, 1, 0, 2, 14, 61, 140, 186]

/** 和後端一樣：24 小時與 7 天逐小時、30 天逐日。 */
function busySeries(days: number) {
  const daily = days > 7
  const count = daily ? days : days * 24
  return Array.from({ length: count }, (_, i) => {
    const total = SHAPE[i % 24]! * (daily ? 12 : 1)
    const status_5xx = i % 24 === 5 ? 12 : 0
    const status_4xx = Math.round(total * 0.05)
    return {
      bucket: new Date(NOW - (count - 1 - i) * (daily ? 86_400_000 : 3_600_000)).toISOString(),
      total, status_2xx: total - status_4xx - status_5xx, status_3xx: 0, status_4xx, status_5xx,
      p95_ms: total === 0 ? 0 : status_5xx ? 2000 : total > 100 ? 1000 : 500,
    }
  })
}

const failure = (minutes: number, kind: string, failure_class: string, fn: string, status: number, id: string) => ({
  occurred_at: new Date(NOW - minutes * 60_000).toISOString(), request_id: id, trace_id: null, kind, failure_class,
  function: fn, route: '/api/synthetic', status, error_code: 'synthetic', user_id: null, classroom_id: null,
  duration_ms: 900, retry_count: 0, model: null,
})

const periodDays = (request: Request) => Number(new URL(request.url).searchParams.get('period_days') ?? '1')

export const adminOverviewHandlers = [
  http.get('/health', () => {
    if (scenario() === 'unreadable') return HttpResponse.error()
  }),
  http.get('/ready', () => {
    if (scenario() === 'unreadable') return HttpResponse.json({ error: { code: 'database_unavailable', request_id: 'overview' } }, { status: 503 })
  }),
  http.get('/api/admin/health', ({ request }) => {
    if (scenario() === 'unreadable') return HttpResponse.json({ error: { code: 'internal', request_id: 'overview' } }, { status: 500 })
    const down = scenario() === 'down'
    if (scenario() !== 'busy' && !down) return
    const days = periodDays(request)
    const series = busySeries(days)
    const total = series.reduce((sum, p) => sum + p.total, 0)
    return HttpResponse.json({
      status: down ? 'unhealthy' : 'degraded', period_days: days,
      database: down ? { status: 'unhealthy', response_time_ms: null } : { status: 'healthy', response_time_ms: 3 },
      services: { total: 4, healthy: 3, unhealthy: 1, unknown: 0 },
      pool: { size: 7, idle: 3, max: 10 },
      process: { started_at: '2026-10-28T23:00:00Z', uptime_seconds: 4 * 86_400 + 7200, version: 'abc1234' },
      maintenance: false, cleanup: { last_success_at: '2026-11-01T19:00:00Z' }, stats_available: true,
      requests: { total, error_5xx_ratio: series.reduce((sum, p) => sum + p.status_5xx, 0) / total, p95_ms: 1000 },
      open_complaints: 2, active_error_fingerprints: 3,
    })
  }),
  http.get('/api/admin/health/timeseries', ({ request }) => {
    if (scenario() !== 'busy') return
    const days = periodDays(request)
    return HttpResponse.json({
      period_days: days, bucket: days > 7 ? 'day' : 'hour', requests_available: true, requests: busySeries(days),
      diagnostics_available: true,
      diagnostic_breakdown: [
        { kind: 'login', failure_class: 'invalid_credentials', count: 11 },
        { kind: 'ai', failure_class: 'timeout', count: 9 },
        { kind: 'ai', failure_class: 'rate_limited', count: 5 },
        { kind: 'ai', failure_class: 'invalid_output', count: 4 },
        { kind: 'account_lock', failure_class: 'account_locked', count: 1 },
      ],
    })
  }),
  http.get('/api/admin/status', ({ request }) => {
    if (scenario() !== 'busy' && scenario() !== 'down') return
    return HttpResponse.json({
      service: 'ok', database: 'ok', period: new URL(request.url).searchParams.get('period') ?? '24h', diagnostics_available: true,
      statistics: { ai_status: 'has_failures', ai_calls: 412, ai_failures: 14, ai_invalid_outputs: 4, login_failures: 11, account_locks: 1 },
      recent_errors: [
        failure(42, 'ai', 'timeout', 'chat_reply', 504, '3f1c0a52-7b1e-4c1f-9d0a-52e1c7a90b11'),
        failure(58, 'ai', 'invalid_output', 'summary', 502, 'a90d4e17-0c3b-4f0e-8a55-1f2b9c6d7e80'),
        failure(131, 'login', 'invalid_credentials', 'password_login', 401, '5be27c94-18fd-4a7a-b7c2-9e4406d1aa3f'),
      ],
    })
  }),
  http.get('/api/activities', () => {
    if (scenario()) return HttpResponse.json({ items: [], next_cursor: null })
  }),
  http.get('/api/dashboard/class', () => {
    if (scenario() !== 'participation') return
    return HttpResponse.json({
      masked: true, students_total: 30, students_participating: 12,
      activities: [{
        activity_id: '00000000-0000-4000-8000-0000000000a1', title: '第一週討論',
        topics: [
          topic('00000000-0000-4000-8000-0000000000b1', '電車難題', 12),
          topic('00000000-0000-4000-8000-0000000000b2', '說謊有沒有可能是對的？如果說實話會傷害你最在乎的人', 6),
        ],
      }],
    })
  }),
  http.get('/api/book-works', () => {
    if (scenario() === 'error') return HttpResponse.json({ error: { code: 'internal', request_id: 'overview' } }, { status: 500 })
  }),
]
