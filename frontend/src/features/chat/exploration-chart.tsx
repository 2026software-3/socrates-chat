import { useId } from 'react'
import { useI18n } from '@/i18n'
import { defineMessages } from '@/i18n/define'
import type { ExplorationView } from '@/lib/types'

const messages = defineMessages({
  'zh-TW': { rawScale: '圖表刻度上限：{scale}（依資料調整，不是得分上限）；數值為累積成果。', modelEnd: '這場對話依探索模型自主收尾；未解問題保留如下。', title: '探索成果', note: '分數表示這場對話已累積的探索成果，不是完成率、立場或人格評分。', partial: '部分分析：尚有未評估或證據不足的內容。', empty: '尚無足夠證據建立核心論點。', debt: '探索債務', questions: '尚未解決的問題', experimental: '實驗預覽：參數尚未校準。', critical: '重要未解問題', end: '結束依既有對話規則或學生主動操作。', superseded: '已修正：學生後來改採其他立場，這條線保留作紀錄。' },
  en: { rawScale: 'Chart scale: {scale} (adjusted to the data, not a score limit); values are accumulated evidence.', modelEnd: 'The exploration model ended this discussion; unresolved questions remain below.', title: 'Exploration outcomes', note: 'Scores reflect accumulated exploration in this discussion, not completion, stance, or personality.', partial: 'Partial analysis: some content is unevaluated or has insufficient evidence.', empty: 'Insufficient evidence to establish a core claim.', debt: 'Exploration debt', questions: 'Unresolved questions', experimental: 'Experimental preview: parameters are not calibrated.', critical: 'Critical unresolved question', end: 'Ended under existing dialogue rules or by the student.', superseded: 'Revised: the student later took another position; this line is kept for reference.' },
  es: { rawScale: 'Escala: {scale} (ajustada a los datos, no es un límite de puntos); valores acumulados.', modelEnd: 'El modelo de exploración cerró el diálogo; las preguntas pendientes se conservan abajo.', title: 'Resultados de exploración', note: 'Los puntos reflejan la exploración acumulada, no el porcentaje completado, la postura ni la personalidad.', partial: 'Análisis parcial: hay contenido sin evaluar o sin evidencia suficiente.', empty: 'No hay evidencia suficiente para establecer un argumento central.', debt: 'Deuda de exploración', questions: 'Preguntas pendientes', experimental: 'Vista experimental: parámetros sin calibrar.', critical: 'Pregunta crítica pendiente', end: 'Finalizó según las reglas existentes o por decisión del estudiante.', superseded: 'Revisada: el estudiante adoptó después otra postura; esta línea se conserva como referencia.' },
})

/** 模型偶爾把代號（如 `choice_vs_determinism`）當成標籤，這種標籤不給學生看，改用學生的主張。 */
const isIdentifier = (label: string) => /^[a-z0-9]+(_[a-z0-9]+)+$/.test(label.trim())

export function ExplorationChart({ view }: { view: ExplorationView }) {
  const { lang } = useI18n()
  const t = messages[lang]
  const title = useId()
  const uncapped = view.axis_cap === null
  const cap = view.axis_cap ?? 100
  const valid = view.axes.every((a) => Number.isFinite(a.score) && a.score >= 0 && (uncapped || a.score <= cap) && Number.isFinite(a.debt) && a.debt >= 0)
  const axes = valid ? view.axes.map((a) => {
    const unnamed = isIdentifier(a.label) && a.stance_summary.trim() !== ''
    return { ...a, unnamed, label: unnamed ? a.stance_summary : a.label }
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
  return <section aria-labelledby={title} className="space-y-4 border border-ink-faint p-4 text-ink" data-testid="exploration-view">
    <h2 id={title} className="type-h2">{t.title}</h2>
    <p className="type-note text-ink-soft">{t.note}</p>
    {uncapped && <p className="type-note text-ink-soft">{t.rawScale.replace('{scale}', String(Number(scale.toFixed(1))))}</p>}
    {view.experimental && <p className="type-note text-ink-soft">{t.experimental}</p>}
    {(view.status === 'partial' || !valid) && <p role="status" className="type-note text-ink-soft">{t.partial}</p>}
    {axes.length === 0 ? <p className="type-body">{t.empty}</p> : <>
      {radar && <svg viewBox="0 0 440 360" role="img" aria-label={t.title} className="mx-auto h-auto w-full max-w-md" data-testid="exploration-radar">
        {[25, 50, 75, 100].map((r) => <polygon key={r} points={polygon(axes.map(() => r))} className="fill-none stroke-ink-faint" />)}
        {axes.map((a, i) => { const [x,y] = point(i,100); return <line key={a.branch_id} x1={220} y1={180} x2={x} y2={y} className="stroke-ink-faint" /> })}
        <polygon points={polygon(axes.map((a) => a.score / scale * 100))} className="fill-aerugo-wash stroke-aerugo" strokeWidth={2} data-testid="exploration-shape" />
        {axes.map((a,i) => { const [x,y] = point(i,118); const cosine = Math.cos(-Math.PI/2+i*2*Math.PI/axes.length); const label = Array.from(a.label); return <text key={a.branch_id} x={x} y={y} dominantBaseline="middle" textAnchor={Math.abs(cosine) < 0.2 ? 'middle' : cosine > 0 ? 'start' : 'end'} className="type-note fill-ink" aria-hidden="true">{label.length > 8 ? label.slice(0,7).join('') + '…' : a.label}</text> })}
      </svg>}
      <ul className="space-y-4">{axes.map((a) => <li key={a.branch_id} data-testid="exploration-axis" className="space-y-1">
        <p className="type-body-strong break-words">{a.label}: {Number(a.score.toFixed(1))}{uncapped ? null : ` / ${cap}`}</p>
        {a.status === 'superseded' && <p className="type-note text-ink-soft" data-testid="exploration-superseded">{t.superseded}</p>}
        {!radar && <svg viewBox="0 0 100 4" role="img" aria-label={`${a.label}: ${a.score}`} className="w-full"><rect width={100} height={4} className="fill-paper-deep" /><rect width={a.score / scale * 100} height={4} className="fill-aerugo" /></svg>}
        {!a.unnamed && <p className="type-body break-words">{a.stance_summary}</p>}
        <p className="type-note text-ink-soft">{t.debt}: {Number(a.debt.toFixed(1))}</p>
      </li>)}</ul>
    </>}
    {view.remaining_questions.length > 0 && <div className="space-y-2"><h3 className="type-h3">{t.questions}</h3><ul className="space-y-2">{view.remaining_questions.map((q) => <li key={q.id} className="type-body break-words">{q.critical ? `${t.critical}: ` : ''}{q.question}</li>)}</ul></div>}
    {view.termination_reason && <p className="type-note text-ink-soft">{view.termination_reason === 'MODEL_THRESHOLD_TOPIC_FINISHED' ? t.modelEnd : t.end}</p>}
  </section>
}
