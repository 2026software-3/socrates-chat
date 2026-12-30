import { useId, useRef } from 'react'
import { useChartMotion } from '@/components/vedute/chart-motion'
import { InfoHint } from '@/components/vedute/info-hint'
import { StatusChip } from '@/components/vedute/status-chip'
import { useI18n, useT } from '@/i18n'
import { defineMessages } from '@/i18n/define'
import type { ExplorationView } from '@/lib/types'

const messages = defineMessages({
  'zh-TW': { rawScale: '圖表畫到 {scale} 分，這不是分數上限。', title: '探索成果', note: '分數表示這場對話已累積的探索成果，不是完成率、立場或人格評分。', partial: '這份成果可能沒有涵蓋整場對話。', empty: '這場對話還整理不出主要論點。', questions: '尚未解決的問題', critical: '還可以想想：', revised: '已修正', revisedNote: '標示「已修正」的論點，是你後來改採其他立場，保留作紀錄。' },
  en: { rawScale: 'The chart goes up to {scale}; this is not a score limit.', title: 'Exploration outcomes', note: 'Scores reflect accumulated exploration in this discussion, not completion, stance, or personality.', partial: 'These results may not cover the whole discussion.', empty: 'No main point has emerged from this discussion yet.', questions: 'Unresolved questions', critical: 'Worth thinking about: ', revised: 'Revised', revisedNote: 'Points marked "Revised" are ones you later replaced with another position; they are kept as a record.' },
  es: { rawScale: 'El gráfico llega hasta {scale}; no es un límite de puntos.', title: 'Resultados de exploración', note: 'Los puntos reflejan la exploración acumulada, no el porcentaje completado, la postura ni la personalidad.', partial: 'Es posible que estos resultados no abarquen todo el diálogo.', empty: 'Todavía no se distingue un argumento principal en este diálogo.', questions: 'Preguntas pendientes', critical: 'Para seguir pensando: ', revised: 'Revisado', revisedNote: 'Los argumentos marcados como «Revisado» son los que después cambiaste por otra postura; se conservan como registro.' },
})

/** 模型偶爾把代號（如 `choice_vs_determinism`）當成標籤，這種標籤不給學生看，改用學生的主張。 */
const isIdentifier = (label: string) => /^[a-z0-9]+(_[a-z0-9]+)+$/.test(label.trim())

const withoutFullStop = (text: string) => text.trim().replace(/[。.]+$/, '')
const comparable = (text: string) => withoutFullStop(text).toLowerCase().replace(/\s+/g, ' ').replace(/ ?(\p{Script=Han}) ?/gu, '$1')
const OPENING = /^(我(認為|覺得)|i (think|believe) (that )?|(yo )?(creo|pienso) que )/
const LETTING_AI = /^(不?(可以|應該|能|該))讓ai/

/**
 * 標籤和主張是不是同一句話：只忽略句尾句號、大小寫、空白、開頭的「我認為」，以及開頭「（不）可以讓 AI…」省略的「讓 AI」。
 * 其他差異（否定、問號、「有時」等）都可能改變意思，視為不同，兩個都顯示。重複時留較完整的主張。
 */
function repeatsClaim(label: string, claim: string) {
  const short = comparable(label)
  const full = comparable(claim)
  const statement = full.replace(OPENING, '')
  return short !== '' && [full, statement, statement.replace(LETTING_AI, '$1')].includes(short)
}

export function ExplorationChart({ view }: { view: ExplorationView }) {
  const { lang } = useI18n()
  const t = messages[lang]
  const common = useT()
  const title = useId()
  const chart = useRef<SVGSVGElement>(null)
  useChartMotion(chart)
  const uncapped = view.axis_cap === null
  const cap = view.axis_cap ?? 100
  const valid = view.axes.every((a) => Number.isFinite(a.score) && a.score >= 0 && (uncapped || a.score <= cap) && Number.isFinite(a.debt) && a.debt >= 0)
  const axes = valid ? view.axes.map((a) => {
    const claim = withoutFullStop(a.stance_summary)
    const unnamed = claim !== '' && isIdentifier(a.label)
    const titledByClaim = unnamed || repeatsClaim(a.label, a.stance_summary)
    return { ...a, titledByClaim, title: titledByClaim ? claim : a.label, label: unnamed ? claim : a.label }
  }) : []
  const scale = uncapped ? Math.max(100, ...axes.map(a => a.score)) : cap
  const configuredMax = Number(import.meta.env.VITE_EXPLORATION_RADAR_MAX_AXES || 8)
  const radarMax = Number.isInteger(configuredMax) && configuredMax >= 3 ? configuredMax : 8
  const radar = axes.length >= 3 && axes.length <= radarMax
  const point = (i: number, r: number) => {
    const angle = -Math.PI / 2 + i * 2 * Math.PI / axes.length
    return [220 + r * Math.cos(angle), 180 + r * Math.sin(angle)] as const
  }
  const polygon = (values: number[]) => values.map((v, i) => point(i, v).map((n) => n.toFixed(1)).join(',')).join(' ')
  const notes = [
    t.note,
    uncapped && axes.length > 0 && t.rawScale.replace('{scale}', String(Number(scale.toFixed(1)))),
    view.status === 'partial' && t.partial,
    axes.some((a) => a.status === 'superseded') && t.revisedNote,
  ].filter((note) => note !== false)
  return <section aria-labelledby={title} className="space-y-4 border border-ink-faint p-4 text-ink" data-testid="exploration-view">
    <div className="type-h2">
      <h2 id={title} className="type-h2 inline">{t.title}</h2>{' '}
      <InfoHint label={common('common.hint.info')}>
        <span className="block space-y-2">{notes.map((note) => <span key={note} className="block">{note}</span>)}</span>
      </InfoHint>
    </div>
    {axes.length === 0 ? <p className="type-body">{t.empty}</p> : <>
      {radar && <svg ref={chart} viewBox="0 0 440 360" role="img" aria-label={t.title} className="mx-auto h-auto w-full max-w-md" data-testid="exploration-radar">
        {[25, 50, 75, 100].map((r) => <polygon key={r} points={polygon(axes.map(() => r))} className="fill-none stroke-ink-faint" />)}
        {axes.map((a, i) => { const [x,y] = point(i,100); return <line key={a.branch_id} x1={220} y1={180} x2={x} y2={y} className="stroke-ink-faint" /> })}
        <polygon points={polygon(axes.map((a) => a.score / scale * 100))} className="vedute-chart-outline fill-aerugo-wash stroke-aerugo" strokeWidth={2} data-chart-mark="" pathLength={1} data-testid="exploration-shape" />
        {axes.map((a,i) => { const [x,y] = point(i,118); const cosine = Math.cos(-Math.PI/2+i*2*Math.PI/axes.length); const label = Array.from(a.label); return <text key={a.branch_id} x={x} y={y} dominantBaseline="middle" textAnchor={Math.abs(cosine) < 0.2 ? 'middle' : cosine > 0 ? 'start' : 'end'} className="type-note fill-ink" aria-hidden="true">{label.length > 8 ? label.slice(0,7).join('') + '…' : a.label}</text> })}
      </svg>}
      <ul className="space-y-4">{axes.map((a) => <li key={a.branch_id} data-testid="exploration-axis" className="space-y-1">
        <p className="type-body-strong break-words">{a.title}: {Number(a.score.toFixed(1))}{uncapped ? null : ` / ${cap}`}</p>
        {a.status === 'superseded' && <p data-testid="exploration-superseded"><StatusChip tone="inactive">{t.revised}</StatusChip></p>}
        {!radar && <svg viewBox="0 0 100 4" role="img" aria-label={`${a.title}: ${a.score}`} className="w-full"><rect width={100} height={4} className="fill-paper-deep" /><rect width={a.score / scale * 100} height={4} className="vedute-chart-reveal fill-aerugo" /></svg>}
        {!a.titledByClaim && <p className="type-body break-words">{a.stance_summary}</p>}
      </li>)}</ul>
    </>}
    {view.remaining_questions.length > 0 && <div className="space-y-2"><h3 className="type-h3">{t.questions}</h3><ul className="space-y-2">{view.remaining_questions.map((q) => <li key={q.id} className="type-body break-words">{q.critical ? `${t.critical}` : ''}{q.question}</li>)}</ul></div>}
  </section>
}
