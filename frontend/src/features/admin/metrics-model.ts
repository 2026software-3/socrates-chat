export type MetricType = 'counter' | 'gauge' | 'histogram' | 'summary' | 'untyped'

export type MetricSample = {
  name: string
  labels: Record<string, string>
  value: number
}

export type MetricFamily = {
  name: string
  type: MetricType
  help: string
  samples: MetricSample[]
}

export type RouteMetricRow = {
  method: string
  route: string
  total: number
  errors5xx: number
  aborted: number
  avgMs: number | null
  p95Ms: number | null
}

export type AiMetricRow = {
  fn: string
  total: number
  ok: number
  invalidOutputs: number
  failures: number
  retries: number
  p95Ms: number | null
}

export type JobMetricRow = {
  job: string
  inFlight: number
  ok: number
  degraded: number
  skipped: number
  failed: number
  aborted: number
  p95Ms: number | null
}

export type ErrorCodeRow = {
  code: string
  count: number
}

export type OutcomeGroupRow = {
  name: string
  total: number
  ok: number
  failures: number
  p95Ms?: number | null
}

export type MetricsSummary = {
  familyCount: number
  sampleCount: number
  process: {
    version: string | null
    uptimeSeconds: number | null
    maintenanceOn: boolean | null
    lastCleanupTimestamp: number | null
  }
  live: {
    httpInFlight: number
    liveRepliesActive: number
    voiceSessionsActive: number
    backgroundJobsInFlight: number
    dbPool: { active: number; idle: number; max: number; size: number } | null
    servicesUp: { service: string; up: boolean }[]
  }
  http: {
    totalRequests: number
    statusClasses: { '2xx': number; '3xx': number; '4xx': number; '5xx': number; other: number }
    abortedTotal: number
    timeoutsTotal: number
    errorsTotal: number
    topErrors: ErrorCodeRow[]
    routes: RouteMetricRow[]
  }
  ai: {
    totalCalls: number
    okCalls: number
    invalidOutputs: number
    failedCalls: number
    retriesTotal: number
    functions: AiMetricRow[]
  }
  jobs: {
    inFlightTotal: number
    totalRuns: number
    items: JobMetricRow[]
  }
  dependencies: {
    serviceProbes: OutcomeGroupRow[]
    translations: OutcomeGroupRow[]
    bookSourceLookups: OutcomeGroupRow[]
    complaintMails: { ok: number; skipped: number; failures: number; total: number }
    authEvents: OutcomeGroupRow[]
    /** 語音辨識／合成節點的請求（每個節點嘗試算一次）；`name` 是 `asr`／`tts`，非 ok 的結果都算失敗 */
    voiceService: OutcomeGroupRow[]
    /** 語音回合失敗的原因碼（與 `socrates.turn.failed` 的 `code` 相同），次數多的在前 */
    voiceTurnFailures: { reason: string; count: number }[]
    /**
     * 每句話走到語音漏斗的哪一關（`socrates_voice_turn_funnel_total{stage}`），依漏斗順序排列；
     * 還沒有任何語音回合時 `stages` 是空的。
     */
    voiceTurnFunnel: VoiceTurnFunnel
    diagnosticWritesDropped: number
    traceSpansDropped: number
    errorFingerprintsDropped: number
  }
}

/** 語音漏斗的階段，依句子走過的順序（與後端 `voice_orchestrator::funnel` 相同）。 */
export const VOICE_FUNNEL_STAGES = [
  'speech_detected',
  'too_short',
  'asr_requested',
  'empty_transcript',
  'transcribed',
  'delivered',
] as const

export type VoiceFunnelStage = (typeof VOICE_FUNNEL_STAGES)[number]

export type VoiceTurnFunnel = {
  stages: { stage: string; count: number }[]
  /** 每次講話成功傳到 LLM 的比率：`delivered ÷ speech_detected`；還沒偵測到任何開口時是 `null`。 */
  deliveryRate: number | null
}

/**
 * 已知的階段固定依漏斗順序、零也列出（看得出「卡在哪一關」）；後端日後新增的階段排在後面。
 * 完全沒有樣本代表還沒有語音回合，回傳空的漏斗。
 */
export function summarizeVoiceFunnel(samples: { labels: Record<string, string>; value: number }[]): VoiceTurnFunnel {
  const counts = new Map<string, number>()
  for (const s of samples) {
    const stage = s.labels.stage ?? 'unknown'
    counts.set(stage, (counts.get(stage) ?? 0) + finiteOrZero(s.value))
  }
  if ([...counts.values()].every((n) => n <= 0)) return { stages: [], deliveryRate: null }
  const known: string[] = [...VOICE_FUNNEL_STAGES]
  const extra = [...counts.keys()].filter((stage) => !known.includes(stage)).sort()
  const stages = [...known, ...extra].map((stage) => ({ stage, count: counts.get(stage) ?? 0 }))
  const detected = counts.get('speech_detected') ?? 0
  return { stages, deliveryRate: detected > 0 ? (counts.get('delivered') ?? 0) / detected : null }
}

function parseValue(raw: string): number | null {
  if (raw === '+Inf' || raw === 'Inf') return Number.POSITIVE_INFINITY
  if (raw === '-Inf') return Number.NEGATIVE_INFINITY
  if (raw === 'NaN') return Number.NaN
  const n = Number(raw)
  return Number.isNaN(n) ? null : n
}

function unescapeLabel(raw: string): string {
  let out = ''
  for (let i = 0; i < raw.length; i += 1) {
    if (raw[i] === '\\' && i + 1 < raw.length) {
      const next = raw[i + 1]
      if (next === 'n') out += '\n'
      else if (next === '"') out += '"'
      else if (next === '\\') out += '\\'
      else out += next
      i += 1
    } else {
      out += raw[i]
    }
  }
  return out
}

function parseLabels(src: string): Record<string, string> | null {
  const labels: Record<string, string> = {}
  let i = 0
  const len = src.length
  while (i < len) {
    while (i < len && (src[i] === ' ' || src[i] === '\t' || src[i] === ',')) i += 1
    if (i >= len) break
    const keyStart = i
    while (i < len && src[i] !== '=' && src[i] !== ' ' && src[i] !== '\t') i += 1
    const key = src.slice(keyStart, i)
    if (!key) return null
    while (i < len && (src[i] === ' ' || src[i] === '\t')) i += 1
    if (src[i] !== '=') return null
    i += 1
    while (i < len && (src[i] === ' ' || src[i] === '\t')) i += 1
    if (src[i] !== '"') return null
    i += 1
    const valStart = i
    while (i < len && src[i] !== '"') {
      if (src[i] === '\\' && i + 1 < len) i += 2
      else i += 1
    }
    if (i >= len) return null
    labels[key] = unescapeLabel(src.slice(valStart, i))
    i += 1
  }
  return labels
}

export function parsePrometheusText(input: string): MetricFamily[] {
  const families = new Map<string, MetricFamily>()
  const ensure = (name: string): MetricFamily => {
    let f = families.get(name)
    if (!f) {
      f = { name, type: 'untyped', help: '', samples: [] }
      families.set(name, f)
    }
    return f
  }

  for (const rawLine of input.split(/\r?\n/)) {
    const line = rawLine.trim()
    if (!line) continue
    if (line.startsWith('#')) {
      const helpMatch = /^#\s+HELP\s+([a-zA-Z_:][a-zA-Z0-9_:]*)\s+(.*)$/.exec(line)
      if (helpMatch) {
        const [, name, help] = helpMatch
        if (name) ensure(name).help = help ?? ''
        continue
      }
      const typeMatch = /^#\s+TYPE\s+([a-zA-Z_:][a-zA-Z0-9_:]*)\s+(counter|gauge|histogram|summary|untyped)\b/.exec(line)
      if (typeMatch) {
        const [, name, type] = typeMatch
        if (name && type) ensure(name).type = type as MetricType
      }
      continue
    }

    const nameMatch = /^([a-zA-Z_:][a-zA-Z0-9_:]*)/.exec(line)
    if (!nameMatch) continue
    const sampleName = nameMatch[1]
    if (!sampleName) continue
    let cursor = sampleName.length
    let labels: Record<string, string> = {}

    if (line[cursor] === '{') {
      cursor += 1
      let inQuote = false
      const start = cursor
      while (cursor < line.length) {
        const ch = line[cursor]
        if (inQuote) {
          if (ch === '\\') cursor += 2
          else {
            if (ch === '"') inQuote = false
            cursor += 1
          }
        } else if (ch === '"') {
          inQuote = true
          cursor += 1
        } else if (ch === '}') {
          break
        } else {
          cursor += 1
        }
      }
      if (cursor >= line.length || line[cursor] !== '}') continue
      const parsed = parseLabels(line.slice(start, cursor))
      if (!parsed) continue
      labels = parsed
      cursor += 1
    }

    const rest = line.slice(cursor).trim()
    if (!rest) continue
    const valueToken = rest.split(/\s+/)[0]
    if (!valueToken) continue
    const value = parseValue(valueToken)
    if (value === null) continue

    // 直方圖／摘要的 _bucket / _sum / _count 歸在同一個 family 下：
    // - `_bucket` 帶 `le` 標籤時，即使省略了 `# TYPE` 標頭也歸到 base family（並標記為 histogram）
    // - `_sum` / `_count` 只在 base family 確實為 histogram 或 summary 時歸併，避免誤併無關的 `*_count` counter
    let familyName = sampleName
    if (sampleName.endsWith('_bucket') && 'le' in labels) {
      familyName = sampleName.slice(0, -'_bucket'.length)
      const fam = ensure(familyName)
      if (fam.type === 'untyped') fam.type = 'histogram'
    } else if (sampleName.endsWith('_sum') || sampleName.endsWith('_count')) {
      const base = sampleName.replace(/_(?:sum|count)$/, '')
      const baseFamily = families.get(base)
      if (baseFamily && (baseFamily.type === 'histogram' || baseFamily.type === 'summary')) {
        familyName = base
      }
    }
    ensure(familyName).samples.push({ name: sampleName, labels, value })
  }

  return Array.from(families.values())
}

export function estimateHistogramQuantile(
  buckets: { le: number; count: number }[],
  quantile: number,
): number | null {
  if (buckets.length === 0 || !Number.isFinite(quantile) || quantile < 0 || quantile > 1) return null
  const sorted = [...buckets].sort((a, b) => a.le - b.le)
  const total = sorted[sorted.length - 1]?.count ?? 0
  if (total <= 0) return null
  const rank = quantile * total
  let prevBound = 0
  let prevCount = 0
  let hasFinite = false
  for (const bucket of sorted) {
    if (bucket.count >= rank) {
      if (!Number.isFinite(bucket.le)) return hasFinite ? prevBound : null
      const delta = bucket.count - prevCount
      if (delta <= 0) return bucket.le
      const ratio = (rank - prevCount) / delta
      return prevBound + (bucket.le - prevBound) * ratio
    }
    if (Number.isFinite(bucket.le)) {
      prevBound = bucket.le
      hasFinite = true
    }
    prevCount = bucket.count
  }
  return hasFinite ? prevBound : null
}

type HistogramGroup = {
  buckets: { le: number; count: number }[]
  sum: number
  count: number
}

function collectHistograms(
  samples: MetricSample[],
  baseName: string,
  keyFn: (labels: Record<string, string>) => string,
): Map<string, HistogramGroup> {
  const map = new Map<string, HistogramGroup>()
  const ensure = (key: string): HistogramGroup => {
    let g = map.get(key)
    if (!g) {
      g = { buckets: [], sum: 0, count: 0 }
      map.set(key, g)
    }
    return g
  }
  for (const s of samples) {
    const key = keyFn(s.labels)
    if (s.name === `${baseName}_bucket`) {
      const leRaw = s.labels.le
      if (leRaw === undefined) continue
      const le = parseValue(leRaw)
      if (le === null || Number.isNaN(le)) continue
      ensure(key).buckets.push({ le, count: s.value })
    } else if (s.name === `${baseName}_sum`) {
      ensure(key).sum = s.value
    } else if (s.name === `${baseName}_count`) {
      ensure(key).count = s.value
    }
  }
  return map
}

function finiteOrZero(n: number): number {
  return Number.isFinite(n) ? n : 0
}

function summarizeOutcomes(samples: MetricSample[], labelKey: string): OutcomeGroupRow[] {
  const map = new Map<string, OutcomeGroupRow>()
  for (const s of samples) {
    const name = s.labels[labelKey] ?? 'unknown'
    const outcome = s.labels.outcome ?? ''
    const row = map.get(name) ?? { name, total: 0, ok: 0, failures: 0 }
    const v = finiteOrZero(s.value)
    row.total += v
    if (outcome === 'ok' || outcome === 'healthy' || outcome === 'sent') row.ok += v
    else row.failures += v
    map.set(name, row)
  }
  return Array.from(map.values()).sort((a, b) => b.total - a.total || a.name.localeCompare(b.name))
}

export function summarizeMetrics(input: string): MetricsSummary {
  const families = parsePrometheusText(input)
  const byName = new Map(families.map((f) => [f.name, f]))
  const samplesOf = (name: string) => byName.get(name)?.samples ?? []
  const scalarOf = (name: string): number | null => {
    const first = samplesOf(name)[0]
    return first && Number.isFinite(first.value) ? first.value : null
  }

  const buildSample = samplesOf('socrates_build_info')[0]
  const maintenanceRaw = scalarOf('socrates_maintenance_mode')
  const lastCleanupRaw = scalarOf('socrates_last_cleanup_timestamp_seconds')

  const poolSamples = samplesOf('socrates_db_pool_connections')
  let dbPool: MetricsSummary['live']['dbPool'] = null
  if (poolSamples.length > 0) {
    const byState = Object.fromEntries(poolSamples.map((s) => [s.labels.state ?? '', finiteOrZero(s.value)]))
    dbPool = {
      active: byState.active ?? 0,
      idle: byState.idle ?? 0,
      max: byState.max ?? 0,
      size: byState.size ?? 0,
    }
  }

  const servicesUp = samplesOf('socrates_service_up')
    .map((s) => ({ service: s.labels.service ?? 'unknown', up: s.value >= 1 }))
    .sort((a, b) => Number(a.up) - Number(b.up) || a.service.localeCompare(b.service))

  const statusClasses = { '2xx': 0, '3xx': 0, '4xx': 0, '5xx': 0, other: 0 }
  const routeMap = new Map<string, RouteMetricRow>()
  const ensureRoute = (method: string, route: string): RouteMetricRow => {
    const key = `${method}\0${route}`
    let row = routeMap.get(key)
    if (!row) {
      row = { method, route, total: 0, errors5xx: 0, aborted: 0, avgMs: null, p95Ms: null }
      routeMap.set(key, row)
    }
    return row
  }

  let totalRequests = 0
  for (const s of samplesOf('socrates_http_requests_total')) {
    const v = finiteOrZero(s.value)
    totalRequests += v
    const cls = s.labels.status_class
    if (cls === '2xx' || cls === '3xx' || cls === '4xx' || cls === '5xx') statusClasses[cls] += v
    else statusClasses.other += v
    const row = ensureRoute(s.labels.method ?? '', s.labels.route ?? '')
    row.total += v
    if (cls === '5xx') row.errors5xx += v
  }

  let abortedTotal = 0
  for (const s of samplesOf('socrates_http_requests_aborted_total')) {
    const v = finiteOrZero(s.value)
    abortedTotal += v
    ensureRoute(s.labels.method ?? '', s.labels.route ?? '').aborted += v
  }

  const timeoutsTotal = samplesOf('socrates_http_request_timeouts_total').reduce((acc, s) => acc + finiteOrZero(s.value), 0)
  const errorCodeMap = new Map<string, number>()
  let errorsTotal = 0
  for (const s of samplesOf('socrates_http_request_errors_total')) {
    const v = finiteOrZero(s.value)
    errorsTotal += v
    const code = s.labels.error_code ?? 'unknown'
    errorCodeMap.set(code, (errorCodeMap.get(code) ?? 0) + v)
  }
  const topErrors: ErrorCodeRow[] = Array.from(errorCodeMap.entries())
    .filter(([, count]) => count > 0)
    .map(([code, count]) => ({ code, count }))
    .sort((a, b) => b.count - a.count || a.code.localeCompare(b.code))

  const httpHists = collectHistograms(
    samplesOf('socrates_http_request_duration_seconds'),
    'socrates_http_request_duration_seconds',
    (l) => `${l.method ?? ''}\0${l.route ?? ''}`,
  )
  for (const [key, hist] of httpHists) {
    const [method = '', route = ''] = key.split('\0')
    const row = ensureRoute(method, route)
    if (hist.count > 0) {
      row.avgMs = Math.round((hist.sum / hist.count) * 1000)
      const p95Sec = estimateHistogramQuantile(hist.buckets, 0.95)
      row.p95Ms = p95Sec === null ? null : Math.round(p95Sec * 1000)
    }
  }
  const routes = Array.from(routeMap.values()).sort(
    (a, b) => b.errors5xx - a.errors5xx || b.total - a.total || a.route.localeCompare(b.route),
  )

  const aiMap = new Map<string, AiMetricRow>()
  const ensureAi = (fn: string): AiMetricRow => {
    let row = aiMap.get(fn)
    if (!row) {
      row = { fn, total: 0, ok: 0, invalidOutputs: 0, failures: 0, retries: 0, p95Ms: null }
      aiMap.set(fn, row)
    }
    return row
  }
  let aiTotal = 0
  let aiOk = 0
  let aiInvalidOutputs = 0
  let aiFailures = 0
  for (const s of samplesOf('socrates_ai_requests_total')) {
    const v = finiteOrZero(s.value)
    const row = ensureAi(s.labels.function ?? 'unknown')
    row.total += v
    aiTotal += v
    if (s.labels.outcome === 'ok') {
      row.ok += v
      aiOk += v
    } else if (s.labels.outcome === 'invalid_output') {
      row.invalidOutputs += v
      aiInvalidOutputs += v
    } else {
      row.failures += v
      aiFailures += v
    }
  }
  let aiRetries = 0
  for (const s of samplesOf('socrates_ai_retries_total')) {
    const v = finiteOrZero(s.value)
    aiRetries += v
    ensureAi(s.labels.function ?? 'unknown').retries += v
  }
  const aiHists = collectHistograms(
    samplesOf('socrates_ai_request_duration_seconds'),
    'socrates_ai_request_duration_seconds',
    (l) => l.function ?? 'unknown',
  )
  for (const [fn, hist] of aiHists) {
    const p95Sec = estimateHistogramQuantile(hist.buckets, 0.95)
    if (p95Sec !== null) ensureAi(fn).p95Ms = Math.round(p95Sec * 1000)
  }
  const aiFunctions = Array.from(aiMap.values()).sort(
    (a, b) => b.failures - a.failures || b.invalidOutputs - a.invalidOutputs || b.total - a.total,
  )

  const jobMap = new Map<string, JobMetricRow>()
  const ensureJob = (job: string): JobMetricRow => {
    let row = jobMap.get(job)
    if (!row) {
      row = { job, inFlight: 0, ok: 0, degraded: 0, skipped: 0, failed: 0, aborted: 0, p95Ms: null }
      jobMap.set(job, row)
    }
    return row
  }
  let jobsInFlightTotal = 0
  for (const s of samplesOf('socrates_background_jobs_in_flight')) {
    const v = finiteOrZero(s.value)
    jobsInFlightTotal += v
    ensureJob(s.labels.job ?? 'unknown').inFlight += v
  }
  let jobsTotalRuns = 0
  for (const s of samplesOf('socrates_background_jobs_total')) {
    const v = finiteOrZero(s.value)
    jobsTotalRuns += v
    const row = ensureJob(s.labels.job ?? 'unknown')
    const outcome = s.labels.outcome
    if (outcome === 'ok') row.ok += v
    else if (outcome === 'degraded') row.degraded += v
    else if (outcome === 'skipped') row.skipped += v
    else if (outcome === 'aborted' || outcome === 'abandoned') row.aborted += v
    else row.failed += v
  }
  const jobHists = collectHistograms(
    samplesOf('socrates_background_job_duration_seconds'),
    'socrates_background_job_duration_seconds',
    (l) => l.job ?? 'unknown',
  )
  for (const [job, hist] of jobHists) {
    const p95Sec = estimateHistogramQuantile(hist.buckets, 0.95)
    if (p95Sec !== null) ensureJob(job).p95Ms = Math.round(p95Sec * 1000)
  }
  const jobItems = Array.from(jobMap.values()).sort(
    (a, b) => b.inFlight - a.inFlight || b.failed - a.failed || b.degraded - a.degraded || a.job.localeCompare(b.job),
  )

  const complaintMails = { ok: 0, skipped: 0, failures: 0, total: 0 }
  for (const s of samplesOf('socrates_complaint_mails_total')) {
    const v = finiteOrZero(s.value)
    complaintMails.total += v
    if (s.labels.outcome === 'sent' || s.labels.outcome === 'ok') complaintMails.ok += v
    else if (s.labels.outcome === 'skipped') complaintMails.skipped += v
    else complaintMails.failures += v
  }

  const diagnosticWritesDropped = samplesOf('socrates_diagnostic_writes_dropped_total').reduce(
    (acc, s) => acc + finiteOrZero(s.value),
    0,
  )
  const traceSpansDropped = samplesOf('socrates_trace_spans_dropped_total').reduce(
    (acc, s) => acc + finiteOrZero(s.value),
    0,
  )
  const errorFingerprintsDropped = samplesOf('socrates_error_fingerprints_dropped_total').reduce(
    (acc, s) => acc + finiteOrZero(s.value),
    0,
  )

  const attachDurationP95 = (
    rows: OutcomeGroupRow[],
    metricBase: string,
    labelKey: string,
  ): OutcomeGroupRow[] => {
    const hists = collectHistograms(samplesOf(metricBase), metricBase, (l) => l[labelKey] ?? 'unknown')
    return rows.map((row) => {
      const hist = hists.get(row.name)
      const p95Sec = hist ? estimateHistogramQuantile(hist.buckets, 0.95) : null
      return p95Sec === null ? row : { ...row, p95Ms: Math.round(p95Sec * 1000) }
    })
  }

  const serviceProbes = attachDurationP95(
    summarizeOutcomes(samplesOf('socrates_service_probes_total'), 'service'),
    'socrates_service_probe_duration_seconds',
    'service',
  )
  const translations = attachDurationP95(
    summarizeOutcomes(samplesOf('socrates_translations_total'), 'provider'),
    'socrates_translation_duration_seconds',
    'provider',
  )

  return {
    familyCount: families.length,
    sampleCount: families.reduce((acc, f) => acc + f.samples.length, 0),
    process: {
      version: buildSample?.labels.version ?? null,
      uptimeSeconds: scalarOf('socrates_process_uptime_seconds'),
      maintenanceOn: maintenanceRaw === null ? null : maintenanceRaw >= 1,
      lastCleanupTimestamp: lastCleanupRaw && lastCleanupRaw > 0 ? lastCleanupRaw : null,
    },
    live: {
      httpInFlight: scalarOf('socrates_http_requests_in_flight') ?? 0,
      liveRepliesActive: scalarOf('socrates_live_replies_active') ?? 0,
      voiceSessionsActive: scalarOf('socrates_voice_sessions_active') ?? 0,
      backgroundJobsInFlight: jobsInFlightTotal,
      dbPool,
      servicesUp,
    },
    http: {
      totalRequests,
      statusClasses,
      abortedTotal,
      timeoutsTotal,
      errorsTotal,
      topErrors,
      routes,
    },
    ai: {
      totalCalls: aiTotal,
      okCalls: aiOk,
      invalidOutputs: aiInvalidOutputs,
      failedCalls: aiFailures,
      retriesTotal: aiRetries,
      functions: aiFunctions,
    },
    jobs: {
      inFlightTotal: jobsInFlightTotal,
      totalRuns: jobsTotalRuns,
      items: jobItems,
    },
    dependencies: {
      serviceProbes,
      translations,
      bookSourceLookups: summarizeOutcomes(samplesOf('socrates_book_source_lookups_total'), 'provider'),
      complaintMails,
      authEvents: summarizeOutcomes(samplesOf('socrates_auth_events_total'), 'method'),
      voiceService: summarizeOutcomes(samplesOf('socrates_voice_service_requests_total'), 'kind'),
      voiceTurnFailures: samplesOf('socrates_voice_turn_failures_total')
        .map((s) => ({ reason: s.labels.reason ?? 'unknown', count: finiteOrZero(s.value) }))
        .filter((r) => r.count > 0)
        .sort((a, b) => b.count - a.count || a.reason.localeCompare(b.reason)),
      voiceTurnFunnel: summarizeVoiceFunnel(samplesOf('socrates_voice_turn_funnel_total')),
      diagnosticWritesDropped,
      traceSpansDropped,
      errorFingerprintsDropped,
    },
  }
}
