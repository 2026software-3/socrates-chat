import { useEffect, useState, type ReactNode } from 'react'
import { api, isApiError } from '@/lib/api'

type Scores = { p: number; d: number; h: number; f: number; p_raw?: number }
type Row = { revision: number; scores: (Omit<Scores, 'h' | 'f'> & { h: number | null; f: number | null }) | null; reason?: string | null }
type Inspection = {
  strategy?: unknown
  mathematics?: { p_raw: number; p_total: number; p_effective: number; theta_p: number; tau_p: number }
  prompt_version: string
  score_series: Row[]
  snapshot: { scores: Scores; candidate: string; parameters: { stagnation_threshold: number; ready_threshold: number } }
}

/** LOCAL RESEARCH ONLY. Exclude this module and its page integration from product delivery. */
export function ScorePlot({ metric, label, rows, threshold }: {
  metric: 'p' | 'p_raw' | 'd' | 'h'; label: string; rows: Row[]; threshold?: number
}) {
  const sample = (row: Row) => {
    const value = row.scores?.[metric]
    return typeof value === 'number' && Number.isFinite(value) ? value : null
  }
  const values = rows.flatMap(row => { const value = sample(row); return value === null ? [] : [value] })
  const high = Math.max(metric === 'h' ? 1 : 10, threshold ?? 0, ...values) * (metric === 'h' ? 1 : 1.1)
  const first = rows[0]?.revision ?? 0
  const last = rows.at(-1)?.revision ?? first
  const x = (revision: number) => 40 + (revision - first) / Math.max(1, last - first) * 280
  const y = (value: number) => 108 - value / high * 88
  const path = rows.map((row, index) => {
    const value = sample(row)
    if (value === null) return ''
    const connected = index > 0 && sample(rows[index - 1]!) !== null
    return `${connected ? 'L' : 'M'}${x(row.revision)},${y(value)}`
  }).join(' ')
  return <section className="rounded border p-2">
    <h3 className="text-sm font-medium">{label}</h3>
    <svg viewBox="0 0 350 140" className="w-full" role="img" aria-label={`${label} — 每輪分數；缺值斷線`}>
      <path d="M40,20V108H320" fill="none" stroke="currentColor" opacity="0.3" />
      <text x="2" y="26" fontSize="10" fill="currentColor">{high.toFixed(1)}</text>
      <text x="20" y="112" fontSize="10" fill="currentColor">0</text>
      <text x="40" y="132" fontSize="10" fill="currentColor">{first}</text>
      <text x="280" y="132" fontSize="10" fill="currentColor">回合 {last}</text>
      {threshold !== undefined && <g>
        <path d={`M40,${y(threshold)}H320`} stroke="currentColor" strokeDasharray="4 3" opacity="0.5" />
        <text x="180" y={y(threshold) - 4} fontSize="10" fill="currentColor">門檻 {threshold.toFixed(3)}</text>
      </g>}
      <path data-testid="score-line" d={path} fill="none" stroke="currentColor" strokeWidth="2" />
      {rows.map(row => sample(row) !== null
        ? <circle key={row.revision} data-testid="score-point" cx={x(row.revision)} cy={y(sample(row)!)} r="3" fill="currentColor"><title>回合 {row.revision}: {sample(row)}</title></circle>
        : <text key={row.revision} x={x(row.revision)} y="119" fontSize="12" fill="currentColor" aria-label={`回合 ${row.revision} 未計分 ${row.reason ?? ''}`}><title>{row.reason}</title>×</text>)}
    </svg>
  </section>
}

export function LocalScoringLayout({ conversationId, children }: { conversationId: string; children: ReactNode }) {
  // 明確加 ?addcDebug=1 才讀；真正的把關在後端（只有 dynamic-experiment 才有這個端點，staging 可用 EXPLORATION_STAGING_UNLOCK 開啟）。
  // 本機開發一律顯示面板；其他環境要讀到資料才顯示，端點不存在就靜默停止。
  const enabled = new URLSearchParams(window.location.search).get('addcDebug') === '1'
  const localDev = import.meta.env.DEV && ['localhost', '127.0.0.1', '[::1]'].includes(window.location.hostname)
  const [data, setData] = useState<Inspection>()
  const [error, setError] = useState('')
  const visible = enabled && (localDev || data !== undefined)
  useEffect(() => {
    if (!enabled) return
    const controller = new AbortController()
    let timer: ReturnType<typeof setTimeout>
    const read = async () => {
      try {
        const result = await api.get<Inspection>(`/api/conversations/${conversationId}/exploration/debug`, controller.signal)
        if (!controller.signal.aborted) { setData(result); setError('') }
      } catch (e) {
        const unavailable = isApiError(e) && e.status === 404
        if (!controller.signal.aborted) setError(unavailable ? '此對話未啟用本地探索模式。' : '讀取失敗；稍後自動重試。')
        if (unavailable && !localDev) return
      }
      if (!controller.signal.aborted) timer = setTimeout(() => { void read() }, 3000)
    }
    void read()
    return () => { controller.abort(); clearTimeout(timer) }
  }, [conversationId, enabled, localDev])
  return <div className={visible ? 'grid min-h-0 min-w-0 flex-1 gap-4 xl:grid-cols-[minmax(0,1fr)_360px]' : 'flex min-h-0 min-w-0 flex-1 flex-col'}>
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">{children}</div>
    {visible && <aside aria-label="本地函式研究" className="space-y-3 self-start rounded border p-3 xl:sticky xl:top-4 xl:max-h-[90vh] xl:overflow-y-auto">
      <h2 className="font-semibold">本地函式研究</h2>
      <p className="text-muted-foreground text-xs">每 3 秒更新；只讀取紀錄，不呼叫 AI。缺值不補 0。</p>
      {error ? <p role="status">{error}{data ? ' 下方保留上次成功讀取的資料。' : ''}</p> : null}
      {!data && !error ? <p role="status">載入評分紀錄…</p> : null}
      {data && <>
        <p className="text-xs">{data.prompt_version} · {data.snapshot.candidate}</p>
        {data.strategy != null && <details>
          <summary className="cursor-pointer text-sm">探索策略（Phase A；Q 未啟用）</summary>
          <p className="text-xs">候選評估為模型估計；局部收斂不等於全域收尾。</p>
          <pre className="overflow-x-auto whitespace-pre-wrap text-xs">{JSON.stringify(data.strategy, null, 2)}</pre>
        </details>}
        {data.mathematics ? <>
          <ScorePlot metric="p_raw" label="P_raw · 原始探索成果" rows={data.score_series} />
          <p className="text-xs">P_total（決策輸入）{data.mathematics.p_total.toFixed(1)} · G(P) {data.mathematics.p_effective.toFixed(4)} · theta_p {data.mathematics.theta_p} · tau_p {data.mathematics.tau_p}</p>
        </> : <ScorePlot metric="p" label="P · 探索進展" rows={data.score_series} />}
        <ScorePlot metric="d" label="D · 未解負債" rows={data.score_series} />
        <ScorePlot metric="h" label="H · 停滯" rows={data.score_series} threshold={data.snapshot.parameters.stagnation_threshold} />
        <p className="text-xs">{data.score_series.at(-1)?.scores?.f === null ? 'F 本輪未觀測；已保存參考值：' : '最後有效狀態：F = '}{data.snapshot.scores.f.toFixed(4)} ／ 門檻 {data.snapshot.parameters.ready_threshold}</p>
        {!data.score_series.length ? <p>尚無評分回合。</p> : null}
        <details><summary className="cursor-pointer text-sm">逐輪數值與未計分原因</summary>
          <div className="overflow-x-auto"><table className="w-full text-xs"><thead><tr>{['回合', 'P', 'D', 'H', 'F'].map(label => <th key={label}>{label}</th>)}</tr></thead>
            <tbody>{data.score_series.map(row => <tr key={row.revision}><th>{row.revision}{row.scores && row.reason ? <span className="block text-xs">{row.reason}</span> : null}{row.scores && (row.scores.h === null || row.scores.f === null) ? <span className="block text-xs">P／D 已計入；H／F 未觀測</span> : null}</th>{row.scores
              ? (['p', 'd', 'h', 'f'] as const).map(key => <td key={key}>{row.scores![key]?.toFixed(3) ?? '—'}</td>)
              : <td colSpan={4}>未計分：{row.reason}</td>}</tr>)}</tbody></table></div>
        </details>
      </>}
    </aside>}
  </div>
}
