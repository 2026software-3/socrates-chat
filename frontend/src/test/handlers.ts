import { http, HttpResponse } from 'msw'
import { makeConversation } from '@/features/chat/test-data'

export const defaultHandlers = [
  // 學生首頁用它判斷首次使用；預設已有對話，指引不出現
  http.get('/api/conversations', () => HttpResponse.json({ items: [makeConversation()], next_cursor: null })),
  http.get('/api/conversations/:id/recommendations', () => HttpResponse.json({ status: 'no_results', recommendations: [], teacher_reference_list: [], error_code: null, retry_at: null, can_retry: false })),
  http.get('/api/books/:id/editions', () => HttpResponse.json([])),
  http.get('/api/ai-jobs/active', () => HttpResponse.json({ jobs: [] })),
  http.get('/api/me/usage', () => HttpResponse.json({ used: 0, limit: 200, window_secs: 86400, resets_in_secs: null })),
  http.get('/api/parts', () => HttpResponse.json([])),
  http.get('/api/outfits', () => HttpResponse.json([1, 2, 3].map((number) => (
    { number, active: number === 1, clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: null }
  )))),
  http.get('/api/points', () => HttpResponse.json({ balance: 0 })),
  http.get('/api/points/daily', () => HttpResponse.json([])),
  http.get('/api/points/history', () => HttpResponse.json({ items: [], next_cursor: null })),
  http.get('/api/announcements', () => HttpResponse.json({ maintenance: false, announcements: [] })),
  http.get('/api/notifications', () => HttpResponse.json([])),
  http.get('/api/classrooms/:id/ai-provider', () => HttpResponse.json({ provider: null })),
  http.get('/api/conversations/:id/radar', () =>
    HttpResponse.json({ scale: 'legacy', status: 'summary_not_ready', retryable: false, scores: null, dimensions: null, rules_version: null, completed_at: null }),
  ),
  http.get('/api/teacher/keys/models', ({ request }) =>
    HttpResponse.json({ provider: new URL(request.url).searchParams.get('provider'), status: 'no_key', models: [] }),
  ),
  http.get('/api/admin/health', () =>
    HttpResponse.json({
      status: 'healthy',
      period_days: 1,
      database: { status: 'healthy', response_time_ms: 2 },
      services: { total: 0, healthy: 0, unhealthy: 0, unknown: 0 },
      pool: { size: 1, idle: 1, max: 10 },
      process: { started_at: '2026-11-22T00:00:00Z', uptime_seconds: 3600, version: 'test' },
      maintenance: false,
      cleanup: { last_success_at: null },
      stats_available: true,
      requests: { total: 10, error_5xx_ratio: 0, p95_ms: 100 },
      open_complaints: 0,
      active_error_fingerprints: 0,
    }),
  ),
  http.get('/api/admin/health/timeseries', ({ request }) => {
    const periodDays = Number(new URL(request.url).searchParams.get('period_days') ?? '1') || 1
    return HttpResponse.json({
      period_days: periodDays,
      bucket: periodDays > 7 ? 'day' : 'hour',
      requests_available: true,
      requests: [],
      diagnostics_available: true,
      diagnostic_breakdown: [],
    })
  }),
  http.get('/api/book-works', () => HttpResponse.json([])),
  http.get('/api/admin/system-ai', () =>
    HttpResponse.json({
      source: 'env', routing_enabled: true, encryption_configured: true, setting: null, host_model: 'synthetic',
      off_topic_enabled: false, off_topic_model: null, providers: [], keys: [],
    }),
  ),
  http.get('/api/admin/audit-logs', () => HttpResponse.json({ items: [], next_cursor: null })),
  http.get('/api/admin/ai-jobs', () =>
    HttpResponse.json({
      summary: { pending: 0, stale: 0, failed_24h: 0, ready_24h: 0 },
      items: [],
    }),
  ),
  http.get('/api/demo/accounts', () => HttpResponse.json({ error: { code: 'not_found', request_id: 'test' } }, { status: 404 })),
]
