import type { Lang } from '@/i18n/define'
import type { DiagnosticKind, FailureClass, Period } from '@/features/admin/diagnostics-model'

export const PERIOD_DAYS: Record<Period, number> = { '24h': 1, '7d': 7, '30d': 30 }

export type ServiceText = string | Record<string, string>

export function serviceText(text: ServiceText, lang: Lang): string {
  if (typeof text === 'string') return text
  return text[lang] ?? text['zh-TW'] ?? Object.values(text)[0] ?? ''
}

export type Overall = 'healthy' | 'degraded' | 'unhealthy'

export type RequestHealth = { total: number; error_5xx_ratio: number; p95_ms: number }

export type HealthView = {
  status: Overall
  period_days: number
  database: { status: 'healthy' | 'unhealthy'; response_time_ms: number | null }
  services: { total: number; healthy: number; unhealthy: number; unknown: number }
  pool: { size: number; idle: number; max: number }
  process: { started_at: string; uptime_seconds: number; version: string }
  maintenance: boolean
  cleanup: { last_success_at: string | null }
  stats_available: boolean
  requests: RequestHealth | null
  open_complaints?: number | null
  active_error_fingerprints?: number | null
}

export type HourlyRequestPoint = {
  bucket: string
  total: number
  status_2xx: number
  status_3xx: number
  status_4xx: number
  status_5xx: number
  p95_ms: number
}

export type DiagnosticBreakdownItem = {
  kind: DiagnosticKind
  failure_class: FailureClass
  count: number
}

export type HealthTimeseriesView = {
  period_days: number
  bucket: 'hour' | 'day'
  requests_available: boolean
  requests: HourlyRequestPoint[]
  diagnostics_available: boolean
  diagnostic_breakdown: DiagnosticBreakdownItem[]
}

export type ServiceStatus = 'checking' | 'no_data' | 'healthy' | 'unhealthy'
export type ServiceFailure = 'connection_failed' | 'timeout' | 'non_2xx'

export type StatusEvent = {
  status: 'healthy' | 'unhealthy'
  occurred_at: string
  failure: ServiceFailure | null
}

export type ServiceRow = {
  name: string
  label: ServiceText
  impact: ServiceText
  target: string | null
  status: ServiceStatus
  failure: ServiceFailure | null
  response_time_ms: number | null
  checked_at: string | null
  last_healthy_at: string | null
  status_since: string | null
  availability: number | null
  recent_events: StatusEvent[]
}

export type VoiceNodeRow = ServiceRow & {
  node_status: 'active' | 'draining' | 'disabled'
  healthy: boolean
  sessions: number
  max_sessions: number | null
}

export type VoiceServiceKind = 'asr' | 'tts' | 'session'
export type NodeStatus = 'active' | 'draining' | 'disabled'

/** 語音服務節點（S-19.1）：即時語音用的 ASR／TTS，可在管理頁新增、編輯、刪除。 */
export type VoiceServiceNodeRow = ServiceRow & {
  /** 環境節點是 env-asr／env-tts；其他是節點的 UUID */
  id: string
  kind: VoiceServiceKind
  url: string
  node_status: NodeStatus
  healthy: boolean
  in_flight: number
  /** 環境節點由環境變數決定，不能改也不能刪 */
  read_only: boolean
  /** 是否已設定節點密鑰（密鑰內容不會回傳） */
  token_set: boolean
}

export type ServicesView = {
  services: ServiceRow[]
  history_available: boolean
  period_days: number
  voice_nodes: VoiceNodeRow[]
  voice_service_nodes: VoiceServiceNodeRow[]
}

export function splitDuration(seconds: number): { days: number; hours: number; minutes: number } {
  const s = Math.max(0, Math.floor(seconds))
  return { days: Math.floor(s / 86400), hours: Math.floor((s % 86400) / 3600), minutes: Math.floor((s % 3600) / 60) }
}
