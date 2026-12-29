import type { Statistics } from '@/features/admin/diagnostics-model'
import type { HealthView } from '@/features/admin/service-health-model'

/** 門檻與後端 `observability/health.rs` 的 `overall` 相同（S-09.3「整體狀態規則」）。 */
const ERROR_RATIO = 0.01
const SLOW_P95_MS = 3000
const CLEANUP_STALE_MS = 48 * 3_600_000

export type StatusReason = 'database' | 'errors' | 'services' | 'slow' | 'cleanup'

/** 整體狀態不是「正常」的原因，嚴重的在前。 */
export function statusReasons(health: HealthView, now: number): StatusReason[] {
  const { requests } = health
  const lastCleanup = Date.parse(health.cleanup.last_success_at ?? health.process.started_at)
  const checks: [StatusReason, boolean][] = [
    ['database', health.database.status !== 'healthy'],
    ['errors', requests !== null && requests.total > 0 && requests.error_5xx_ratio >= ERROR_RATIO],
    ['services', health.services.unhealthy > 0],
    ['slow', requests !== null && requests.p95_ms > SLOW_P95_MS],
    ['cleanup', now - lastCleanup > CLEANUP_STALE_MS],
  ]
  return checks.filter(([, failed]) => failed).map(([reason]) => reason)
}

export type AttentionKind =
  | 'services'
  | 'complaints'
  | 'aiFailures'
  | 'invalidOutputs'
  | 'fingerprints'
  | 'accountLocks'
  | 'loginFailures'

export type AttentionItem = { kind: AttentionKind; count: number }

/** 需要管理者看一眼的事，數量是 0 或讀不到的不列。 */
export function attentionItems(
  health: HealthView | undefined,
  stats: Statistics | null | undefined,
): AttentionItem[] {
  const counts: [AttentionKind, number | null | undefined][] = [
    ['services', health?.services.unhealthy],
    ['complaints', health?.open_complaints],
    ['aiFailures', stats?.ai_failures],
    ['invalidOutputs', stats?.ai_invalid_outputs],
    ['fingerprints', health?.active_error_fingerprints],
    ['accountLocks', stats?.account_locks],
    ['loginFailures', stats?.login_failures],
  ]
  return counts.flatMap(([kind, count]) => (count ? [{ kind, count }] : []))
}
