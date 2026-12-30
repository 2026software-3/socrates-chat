import { useRef, type Ref } from 'react'
import { useChartMotion } from '@/components/vedute/chart-motion'
import { toggleDetails } from '@/components/vedute/toggle-details'
import { ExplorationChart } from './exploration-chart'
import { StanceRadar } from './stance-radar'
import { useI18n, useT } from '@/i18n'
import type { Lang } from '@/i18n/define'
import type { LocalizedText, RadarView } from '@/lib/types'

const W = 440
const H = 320
const CX = W / 2
const CY = H / 2
const R = 100
const MAX = 5
const AXIS_LABEL_CHARS = 14

const SLOT: Record<Lang, keyof LocalizedText> = { 'zh-TW': 'zh_tw', en: 'en', es: 'es' }

type Axis = { id: string; name: string; description: string; score: number }

function toAxes(radar: RadarView, lang: Lang): Axis[] | null {
  const { dimensions, scores } = radar
  if (!dimensions?.length || !scores) return null
  const axes: Axis[] = []
  for (const dimension of dimensions) {
    const score = scores[dimension.id]
    if (typeof score !== 'number' || !Number.isInteger(score) || score < 0 || score > MAX) return null
    axes.push({ id: dimension.id, name: dimension.name[SLOT[lang]], description: dimension.description[SLOT[lang]], score })
  }
  return axes
}

const shorten = (text: string) => (text.length > AXIS_LABEL_CHARS ? `${text.slice(0, AXIS_LABEL_CHARS - 1)}…` : text)

function RadarChart({ axes, label }: { axes: Axis[]; label: string }) {
  const chart = useRef<SVGSVGElement>(null)
  useChartMotion(chart)
  const angle = (i: number) => -Math.PI / 2 + (i * 2 * Math.PI) / axes.length
  const point = (i: number, r: number) => [CX + r * Math.cos(angle(i)), CY + r * Math.sin(angle(i))] as const
  const polygon = (rs: number[]) => rs.map((r, i) => point(i, r).map((n) => n.toFixed(1)).join(',')).join(' ')
  const rings = Array.from({ length: MAX }, (_, k) => k + 1)

  return (
    <svg ref={chart} viewBox={`0 0 ${W} ${H}`} role="img" aria-label={label} className="mx-auto h-auto w-full max-w-md" data-testid="radar-chart">
      {rings.map((ring) => (
        <polygon
          key={ring}
          points={polygon(axes.map(() => (R * ring) / MAX))}
          className="fill-none stroke-border"
          strokeWidth={ring === MAX ? 1.5 : 1}
        />
      ))}
      {axes.map((axis, i) => {
        const [x, y] = point(i, R)
        return <line key={axis.id} x1={CX} y1={CY} x2={x} y2={y} className="stroke-border" strokeWidth={1} />
      })}
      <polygon
        data-testid="radar-shape"
        data-chart-mark=""
        pathLength={1}
        points={polygon(axes.map((axis) => (R * axis.score) / MAX))}
        className="vedute-chart-outline fill-primary/25 stroke-primary"
        strokeWidth={2}
        strokeLinejoin="round"
      />
      {axes.map((axis, i) => {
        const [x, y] = point(i, (R * axis.score) / MAX)
        return <circle key={axis.id} data-chart-mark="" cx={x} cy={y} r={3.5} className="vedute-chart-dot fill-primary" />
      })}
      {axes.map((axis, i) => {
        const [x, y] = point(i, R + 16)
        const c = Math.cos(angle(i))
        const anchor = Math.abs(c) < 0.2 ? 'middle' : c > 0 ? 'start' : 'end'
        return (
          <text key={axis.id} x={x} y={y} textAnchor={anchor} dominantBaseline="middle" className="fill-foreground" fontSize={13} aria-hidden="true">
            {shorten(axis.name)}
          </text>
        )
      })}
    </svg>
  )
}

export function RadarResult({ radar, detailsRef }: { radar: RadarView; detailsRef?: Ref<HTMLElement> }) {
  const t = useT()
  const { lang } = useI18n()
  const axes = toAxes(radar, lang)
  if (radar.exploration) return <ExplorationChart view={radar.exploration} />
  if (radar.scale === 'stance') return <StanceRadar radar={radar} detailsRef={detailsRef} />

  if (!axes) {
    return (
      <p role="status" className="text-muted-foreground text-sm">
        {t('chat.radar.empty')}
      </p>
    )
  }

  return (
    <div className="space-y-3">
      <figure className="m-0 space-y-3">
        <RadarChart axes={axes} label={t('chat.radar.chartLabel', { max: MAX })} />
        <figcaption>
          <ul className="space-y-2">
            {axes.map((axis, index) => (
              <li key={axis.id}>
                <details className="rounded-lg border px-3 open:pb-3">
                  <summary onClick={toggleDetails} ref={index === 0 ? detailsRef : undefined} className="min-h-11 cursor-pointer py-3 text-sm font-medium break-words">
                    <span>{axis.name}</span>
                    <span className="text-muted-foreground ml-2 font-normal">
                      {t('chat.radar.score', { value: axis.score, max: MAX })}
                    </span>
                  </summary>
                  <p className="text-sm break-words whitespace-pre-wrap">{axis.description}</p>
                </details>
              </li>
            ))}
          </ul>
        </figcaption>
      </figure>
      {axes.every((axis) => axis.score === 0) ? (
        <p role="status" className="text-muted-foreground text-sm">
          {t('chat.radar.allZero')}
        </p>
      ) : null}
    </div>
  )
}
