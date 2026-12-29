import { describe, expect, it } from 'vitest'
import type { Statistics } from '@/features/admin/diagnostics-model'
import { attentionItems, statusReasons } from '@/features/admin/overview-model'
import type { HealthView } from '@/features/admin/service-health-model'

const NOW = Date.parse('2026-11-22T03:00:00Z')

const health = (overrides: Partial<HealthView> = {}): HealthView => ({
  status: 'healthy',
  period_days: 1,
  database: { status: 'healthy', response_time_ms: 3 },
  services: { total: 4, healthy: 4, unhealthy: 0, unknown: 0 },
  pool: { size: 4, idle: 3, max: 10 },
  process: { started_at: '2026-11-10T00:00:00Z', uptime_seconds: 3600, version: 'abc1234' },
  maintenance: false,
  cleanup: { last_success_at: '2026-11-22T01:00:00Z' },
  stats_available: true,
  requests: { total: 1000, error_5xx_ratio: 0, p95_ms: 480 },
  open_complaints: 0,
  active_error_fingerprints: 0,
  ...overrides,
})

const STATS: Statistics = {
  ai_status: 'ok', ai_calls: 12, ai_failures: 0, ai_invalid_outputs: 0, login_failures: 0, account_locks: 0,
}

describe('statusReasons', () => {
  it('gives no reason while every indicator is within the S-09.3 limits', () => {
    expect(statusReasons(health(), NOW)).toEqual([])
    expect(statusReasons(health({ requests: { total: 1000, error_5xx_ratio: 0.0099, p95_ms: 3000 } }), NOW)).toEqual([])
  })

  it.each([
    ['database', { database: { status: 'unhealthy', response_time_ms: null } }],
    ['errors', { requests: { total: 1000, error_5xx_ratio: 0.01, p95_ms: 480 } }],
    ['services', { services: { total: 4, healthy: 3, unhealthy: 1, unknown: 0 } }],
    ['slow', { requests: { total: 1000, error_5xx_ratio: 0, p95_ms: 5000 } }],
    ['cleanup', { cleanup: { last_success_at: '2026-11-20T02:59:00Z' } }],
    ['cleanup', { cleanup: { last_success_at: null } }],
  ] as const)('names %s when it is out of range', (reason, overrides) => {
    expect(statusReasons(health(overrides), NOW)).toEqual([reason])
  })

  it('does not blame a cleanup that has not been due since the process started', () => {
    expect(statusReasons(health({
      cleanup: { last_success_at: null },
      process: { started_at: '2026-11-21T03:00:00Z', uptime_seconds: 86400, version: 'a' },
    }), NOW)).toEqual([])
  })
})

describe('attentionItems', () => {
  it('is empty when nothing needs attention', () => {
    expect(attentionItems(health(), STATS)).toEqual([])
  })

  it('lists each problem once and keeps unparseable output apart from AI failures', () => {
    const items = attentionItems(
      health({ services: { total: 4, healthy: 3, unhealthy: 1, unknown: 0 }, open_complaints: 2, active_error_fingerprints: 3 }),
      { ...STATS, ai_failures: 14, ai_invalid_outputs: 4, login_failures: 11, account_locks: 1 },
    )
    expect(items.map((item) => [item.kind, item.count])).toEqual([
      ['services', 1],
      ['complaints', 2],
      ['aiFailures', 14],
      ['invalidOutputs', 4],
      ['fingerprints', 3],
      ['accountLocks', 1],
      ['loginFailures', 11],
    ])
  })

  it('uses whichever source could be read', () => {
    expect(attentionItems(undefined, { ...STATS, ai_failures: 1 }).map((item) => item.kind)).toEqual(['aiFailures'])
    expect(attentionItems(health({ open_complaints: 1 }), null).map((item) => item.kind)).toEqual(['complaints'])
  })
})
