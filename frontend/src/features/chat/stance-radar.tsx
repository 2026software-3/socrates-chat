import { useRef, type Ref } from 'react'
import { useChartMotion } from '@/components/vedute/chart-motion'
import { toggleDetails } from '@/components/vedute/toggle-details'
import { useI18n, useT } from '@/i18n'
import type { RadarView } from '@/lib/types'
import { LABEL_LINE_HEIGHT, labelLines } from './stance-labels'

const labels = { 'zh-TW': 'zh_tw', en: 'en', es: 'es' } as const
const levelKeys = ['chat.stance.negative2', 'chat.stance.negative1', 'chat.stance.zero', 'chat.stance.positive1', 'chat.stance.positive2'] as const

export function StanceRadar({ radar, detailsRef }: { radar: RadarView; detailsRef?: Ref<HTMLElement> }) {
  const t = useT()
  const { lang } = useI18n()
  const chart = useRef<SVGSVGElement>(null)
  useChartMotion(chart)
  const dimensions = radar.dimensions
  const scores = radar.scores
  if (!dimensions?.length || !scores || Object.entries(scores).some(([id, score]) =>
    !dimensions.some((d) => d.id === id) || !Number.isInteger(score) || score < -2 || score > 2)) {
    return <p role="status">{t('chat.radar.empty')}</p>
  }
  const point = (i: number, radius: number) => {
    const angle = -Math.PI / 2 + (i * 2 * Math.PI) / dimensions.length
    return [220 + radius * Math.cos(angle), 160 + radius * Math.sin(angle)] as const
  }
  const polygon = (radii: number[]) => radii.map((radius, i) => point(i, radius).map((v) => v.toFixed(1)).join(',')).join(' ')
  const radius = (score: number) => (100 * (score + 2)) / 4
  const orderedScores = dimensions.map((dimension) => scores[dimension.id])
  const complete = orderedScores.every((score) => score !== undefined)
  const empty = orderedScores.every((score) => score === undefined)
  return (
    <div className="space-y-3">
      {empty ? <p role="status" className="text-sm font-medium">{t('chat.stance.noEvidence')}</p> : null}
      <figure className="m-0 space-y-3">
        <svg ref={chart} viewBox="0 0 440 320" role="img" aria-label={t('chat.stance.chartLabel')} className="mx-auto h-auto w-full max-w-md" data-testid="radar-chart">
          {[-1, 0, 1, 2].map((level) => <polygon key={level} points={polygon(dimensions.map(() => radius(level)))} className="fill-none stroke-border" strokeWidth={level === 0 ? 2 : 1} />)}
          {dimensions.map((d, i) => {
            const [x, y] = point(i, 100)
            return <line key={d.id} x1={220} y1={160} x2={x} y2={y} className="stroke-border" />
          })}
          {complete ? <polygon data-testid="radar-shape" data-chart-mark="" pathLength={1} points={polygon(orderedScores.map(radius))} className="vedute-chart-outline fill-primary/25 stroke-primary" strokeWidth={2} /> : dimensions.map((d, i) => {
            const next = (i + 1) % dimensions.length
            const a = orderedScores[i]
            const b = orderedScores[next]
            if (a === undefined || b === undefined) return null
            const [x1, y1] = point(i, radius(a))
            const [x2, y2] = point(next, radius(b))
            return <line key={d.id} x1={x1} y1={y1} x2={x2} y2={y2} className="stroke-primary" strokeWidth={2} />
          })}
          {dimensions.map((d, i) => {
            const score = scores[d.id]
            if (score === undefined) return null
            const [x, y] = point(i, radius(score))
            return <circle key={d.id} data-testid="stance-point" data-chart-mark="" cx={x} cy={y} r={3.5} className="vedute-chart-dot fill-primary" />
          })}
          {[-2, -1, 0, 1, 2].map((level) => <text key={level} x={224} y={160 - radius(level)} className="fill-foreground" fontSize={10} aria-hidden="true">{level}</text>)}
          {dimensions.map((d, i) => {
            const [x, y] = point(i, 116)
            const name = d.name[labels[lang]]
            const direction = Math.cos(-Math.PI / 2 + (i * 2 * Math.PI) / dimensions.length)
            const anchor = Math.abs(direction) < 0.2 ? 'middle' : direction > 0 ? 'start' : 'end'
            const lines = labelLines(name)
            const vertical = Math.sin(-Math.PI / 2 + (i * 2 * Math.PI) / dimensions.length)
            // 頂端的標籤往上長、底端的往下長、兩側的以頂點為中線，避免壓到圖形
            const shift = vertical < -0.9 ? lines.length - 1 : vertical > 0.9 ? 0 : (lines.length - 1) / 2
            return (
              <text key={d.id} x={x} y={y - shift * LABEL_LINE_HEIGHT} textAnchor={anchor} dominantBaseline="middle" className="fill-foreground" fontSize={13} aria-hidden="true">
                {lines.map((line, n) => <tspan key={n} x={x} dy={n === 0 ? 0 : LABEL_LINE_HEIGHT}>{line}</tspan>)}
              </text>
            )
          })}
        </svg>
        <figcaption>
          <ul className="space-y-2">
            {dimensions.map((d, index) => {
              const score = scores[d.id]
              const levelKey = score === undefined ? undefined : levelKeys[score + 2]
              return (
                <li key={d.id}>
                  <details className="rounded-lg border px-3 open:pb-3">
                    <summary onClick={toggleDetails} ref={index === 0 ? detailsRef : undefined} className="min-h-11 cursor-pointer py-3 text-sm font-medium break-words">
                      {d.name[labels[lang]]}{' '}
                      <span className="text-muted-foreground font-normal">{score === undefined || !levelKey ? t('chat.stance.unknown') : t('chat.stance.value', { value: score, label: t(levelKey) })}</span>
                    </summary>
                    <p className="text-sm break-words whitespace-pre-wrap">{d.description[labels[lang]]}</p>
                  </details>
                </li>
              )
            })}
          </ul>
        </figcaption>
      </figure>
    </div>
  )
}
