import type { Period } from '@/features/admin/diagnostics-model'

export type TraceStatus = 'ok' | 'error'
export const TRACE_STATUSES: TraceStatus[] = ['ok', 'error']

export type TraceSummary = {
  trace_id: string
  started_at: string
  route: string
  http_status: number
  duration_ms: number
  status: TraceStatus
  span_count: number
  truncated: boolean
}

export type TraceSpan = {
  span_id: string
  parent_span_id: string | null
  kind: 'request' | 'component'
  name: string
  component: string | null
  operation: string | null
  target: string | null
  route: string | null
  http_status: number | null
  status: TraceStatus
  failure_class: string | null
  started_at: string
  duration_ms: number
  truncated: boolean
}

export type TraceDetail = {
  trace_id: string
  spans: TraceSpan[]
}

export type ErrorFingerprintPoint = { bucket: string; count: number }

export type ErrorFingerprintItem = {
  fingerprint: string
  level: 'warn' | 'error'
  target: string
  location: string
  class: string | null
  error_code: string | null
  first_seen: string
  last_seen: string
  total: number
  last_trace_id: string | null
  trend: ErrorFingerprintPoint[]
}

export type FingerprintLevelFilter = '' | 'error' | 'warn'
export const FINGERPRINT_LEVELS: FingerprintLevelFilter[] = ['', 'error', 'warn']

export type ErrorFingerprintList = {
  period: Period
  bucket: 'hour' | 'day'
  items: ErrorFingerprintItem[]
}

const TRACE_ID = /^[0-9a-f]{32}$/

export function isTraceId(value: string): boolean {
  return TRACE_ID.test(value) && value !== '0'.repeat(32)
}

export type TraceSort = 'slowest' | 'newest'
export const TRACE_SORTS: TraceSort[] = ['slowest', 'newest']

export type TraceFilters = {
  from: string
  to: string
  route: string
  status: '' | TraceStatus
  min_duration_ms: string
  sort: '' | TraceSort
}

export const TRACE_FILTERS_EMPTY: TraceFilters = {
  from: '',
  to: '',
  route: '',
  status: '',
  min_duration_ms: '',
  sort: '',
}

export function traceFiltersFromParams(params: URLSearchParams): TraceFilters {
  const from = params.get('from') ?? ''
  const to = params.get('to') ?? ''
  const route = params.get('route') ?? ''
  const status = params.get('status')
  const min = params.get('min_duration_ms') ?? ''
  const sort = params.get('sort')
  return {
    from,
    to,
    route,
    status: status === 'ok' || status === 'error' ? status : '',
    min_duration_ms: /^\d+$/.test(min) ? min : '',
    sort: sort === 'slowest' || sort === 'newest' ? sort : '',
  }
}

export function traceFiltersToParams(filters: TraceFilters): URLSearchParams {
  const params = new URLSearchParams()
  if (filters.from) params.set('from', filters.from)
  if (filters.to) params.set('to', filters.to)
  if (filters.route) params.set('route', filters.route)
  if (filters.status) params.set('status', filters.status)
  if (filters.min_duration_ms) params.set('min_duration_ms', filters.min_duration_ms)
  if (filters.sort) params.set('sort', filters.sort)
  return params
}

export type SpanRow = {
  span: TraceSpan
  depth: number
  /** 離 trace 開始的毫秒數。 */
  offsetMs: number
  /** 起點與寬度都是占整條 trace 的百分比，0–100。 */
  offsetPct: number
  widthPct: number
  /** 與同一個父 span 底下的其他 span 時間重疊，代表並行。 */
  parallel: boolean
}

const MIN_WIDTH_PCT = 0.5

/**
 * 把扁平的 span 清單排成瀑布圖的列：深度優先、同層依開始時間排序。
 * 父 span 不在清單內（trace 被截斷）時，當成根處理，不遺失任何一列。
 */
export function layoutSpans(spans: TraceSpan[]): SpanRow[] {
  if (spans.length === 0) return []

  const start = (s: TraceSpan) => Date.parse(s.started_at)
  const ids = new Set(spans.map((s) => s.span_id))
  const children = new Map<string, TraceSpan[]>()
  const roots: TraceSpan[] = []
  for (const s of spans) {
    const parent = s.parent_span_id
    if (parent === null || parent === s.span_id || !ids.has(parent)) {
      roots.push(s)
    } else {
      const siblings = children.get(parent)
      if (siblings) siblings.push(s)
      else children.set(parent, [s])
    }
  }
  const byStart = (a: TraceSpan, b: TraceSpan) => start(a) - start(b)
  roots.sort(byStart)
  for (const list of children.values()) list.sort(byStart)

  const origin = Math.min(...spans.map(start))
  const end = Math.max(...spans.map((s) => start(s) + s.duration_ms))
  const total = Math.max(end - origin, 1)

  const overlaps = (list: TraceSpan[], s: TraceSpan) =>
    list.some(
      (other) =>
        other !== s && start(other) < start(s) + s.duration_ms && start(s) < start(other) + other.duration_ms,
    )

  const rows: SpanRow[] = []
  const seen = new Set<string>()
  const visit = (s: TraceSpan, depth: number, siblings: TraceSpan[]) => {
    if (seen.has(s.span_id)) return
    seen.add(s.span_id)
    const offsetMs = start(s) - origin
    const offsetPct = (offsetMs / total) * 100
    const widthPct = Math.min(Math.max((s.duration_ms / total) * 100, MIN_WIDTH_PCT), 100 - offsetPct)
    rows.push({ span: s, depth, offsetMs, offsetPct, widthPct, parallel: overlaps(siblings, s) })
    const kids = children.get(s.span_id) ?? []
    for (const kid of kids) visit(kid, depth + 1, kids)
  }
  // 根層（含父 span 被截斷而浮上來的）不標並行，只有同一個父 span 底下的兄弟才比較時間。
  for (const root of roots) visit(root, 0, [root])
  return rows
}

export function formatMs(ms: number): string {
  return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(2)} s`
}
