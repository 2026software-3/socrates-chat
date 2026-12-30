import { useId, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { cn } from 'cn'
import { useChartMotion } from '@/components/vedute/chart-motion'
import { Button } from '@/components/vedute/button'
import { Expand } from '@/components/vedute/expand'
import { InfoHint } from '@/components/vedute/info-hint'
import type { HourlyRequestPoint } from '@/features/admin/service-health-model'
import { useMeasured } from '@/hooks/use-measured'
import { useI18n, useT, type MessageKey } from '@/i18n'

type Series = { key: string; label: MessageKey; fill: string; swatch: string; value: (p: HourlyRequestPoint) => number }

/** 由下往上堆疊的順序。 */
const SERIES: Series[] = [
  { key: 'ok', label: 'admin.charts.ok', fill: 'fill-caeruleum', swatch: 'bg-caeruleum', value: (p) => p.status_2xx + p.status_3xx },
  { key: '4xx', label: 'admin.charts.4xx', fill: 'fill-ochra-graphic', swatch: 'bg-ochra-graphic', value: (p) => p.status_4xx },
  { key: '5xx', label: 'admin.charts.5xx', fill: 'fill-error', swatch: 'bg-error', value: (p) => p.status_5xx },
]

const LEFT = 48
const RIGHT = 6
const HEIGHT = 256
/** 上半請求數、下半 p95，各有自己的刻度，共用時間軸。 */
const REQUESTS = { top: 20, bottom: 142 }
const LATENCY = { top: 176, bottom: 228 }

/** 刻度上限取整齊的數字。 */
function niceMax(value: number): number {
  if (value <= 0) return 1
  const unit = 10 ** Math.floor(Math.log10(value))
  return [1, 2, 3, 4, 5, 6, 8, 10].map((step) => step * unit).find((step) => step >= value) ?? value
}

/** `range` names the period on show: another period draws a new chart, a refresh of the same one moves the bars. */
export function RequestChart({ points, bucket, range = 0 }: { points: HourlyRequestPoint[]; bucket: 'hour' | 'day'; range?: number }) {
  const t = useT()
  const { lang } = useI18n()
  const [selected, setSelected] = useState<number | null>(null)
  const [tableOpen, setTableOpen] = useState(false)
  const tableId = useId()
  const box = useRef<HTMLDivElement>(null)
  const width = Math.max(useMeasured(box, bucket).width, 240)
  useChartMotion(box, `${range} ${width}`)

  const number = useMemo(() => new Intl.NumberFormat(lang), [lang])
  const time = useMemo(
    () => new Intl.DateTimeFormat(lang, bucket === 'hour'
      ? { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }
      : { month: 'numeric', day: 'numeric' }),
    [lang, bucket],
  )

  const count = points.length
  const sum = points.reduce((all, p) => all + p.total, 0)
  if (sum === 0) return <p className="type-note text-ink-soft">{t('admin.charts.noRequestData')}</p>

  const active = selected !== null && selected < count ? selected : null
  const label = (p: HourlyRequestPoint) => time.format(new Date(p.bucket))
  // 沒有請求的時段沒有延遲可言，不畫成 0
  const latency = (p: HourlyRequestPoint) => (p.total > 0 ? p.p95_ms : null)
  const describe = (p: HourlyRequestPoint) => {
    const ms = latency(p)
    return t('admin.charts.point', {
      time: label(p),
      total: number.format(p.total),
      e4: number.format(p.status_4xx),
      e5: number.format(p.status_5xx),
      p95: ms === null ? t('admin.health.noData') : t('admin.health.p95Value', { ms: number.format(ms) }),
    })
  }

  const step = (width - LEFT - RIGHT) / count
  const barWidth = Math.max(Math.min(step - (step > 6 ? 2 : step > 3 ? 1 : 0), 24), 1)
  const center = (i: number) => LEFT + step * i + step / 2
  const requestMax = niceMax(Math.max(...points.map((p) => p.total)))
  const latencyMax = niceMax(Math.max(...points.map((p) => latency(p) ?? 0)))
  const requestY = (v: number) => REQUESTS.bottom - (v / requestMax) * (REQUESTS.bottom - REQUESTS.top)
  const latencyY = (v: number) => LATENCY.bottom - (v / latencyMax) * (LATENCY.bottom - LATENCY.top)

  let line = ''
  points.forEach((p, i) => {
    const ms = latency(p)
    if (ms === null) return
    const connected = i > 0 && latency(points[i - 1]!) !== null
    line += `${connected ? 'L' : 'M'}${center(i).toFixed(1)} ${latencyY(ms).toFixed(1)}`
    // 前後都沒有資料的單點也要看得到
    if (!connected && (i === count - 1 || latency(points[i + 1]!) === null)) line += 'h0.01'
  })

  const tickCount = Math.min(width < 420 ? 3 : 5, count)
  const ticks = Array.from({ length: tickCount }, (_, k) =>
    tickCount === 1 ? 0 : Math.round((k * (count - 1)) / (tickCount - 1)))

  const point = (event: PointerEvent<SVGSVGElement>) => {
    const x = event.clientX - event.currentTarget.getBoundingClientRect().left
    setSelected(Math.min(count - 1, Math.max(0, Math.floor((x - LEFT) / step))))
  }
  const move = (event: KeyboardEvent) => {
    const from = active ?? count - 1
    const page = Math.max(1, Math.round(count / 7))
    const next: Record<string, number | null> = {
      ArrowLeft: from - 1, ArrowDown: from - 1, ArrowRight: from + 1, ArrowUp: from + 1,
      PageDown: from - page, PageUp: from + page, Home: 0, End: count - 1, Escape: null,
    }
    const target = next[event.key]
    if (target === undefined) return
    event.preventDefault()
    setSelected(target === null ? null : Math.min(count - 1, Math.max(0, target)))
  }

  const current = points[active ?? count - 1]!
  const activeLatency = active === null ? null : latency(points[active]!)

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-start justify-between gap-x-4">
        <div className="flex min-h-11 min-w-0 flex-1 basis-48 items-start gap-2">
          <p className="type-note min-w-0 text-ink tabular-nums">
            {active === null ? t('admin.charts.hint', { total: number.format(sum) }) : describe(points[active]!)}
          </p>
          <InfoHint label={t('common.hint.about', { topic: t('admin.charts.requestTrendTitle') })} className="-mt-3">{t('admin.charts.howTo')}</InfoHint>
        </div>
        <Button
          type="button"
          variant="link"
          className="-mr-4"
          aria-expanded={tableOpen}
          aria-controls={tableOpen ? tableId : undefined}
          onClick={() => setTableOpen((open) => !open)}
        >
          {t(tableOpen ? 'admin.charts.hideTable' : 'admin.charts.showTable')}
        </Button>
      </div>

      <div ref={box}>
        <svg
          viewBox={`0 0 ${width} ${HEIGHT}`}
          height={HEIGHT}
          className="block w-full cursor-crosshair touch-pan-y focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-chalk"
          role="slider"
          tabIndex={0}
          aria-label={t('admin.charts.requestTrendTitle')}
          aria-valuemin={1}
          aria-valuemax={count}
          aria-valuenow={(active ?? count - 1) + 1}
          aria-valuetext={describe(current)}
          onKeyDown={move}
          onPointerDown={point}
          onPointerMove={point}
          onPointerLeave={(event) => {
            if (event.pointerType === 'mouse') setSelected(null)
          }}
        >
          <g className="type-note fill-ink-soft tabular-nums" aria-hidden="true">
            <text x={0} y={12}>{t('admin.health.requests')}</text>
            <text x={0} y={168}>{t('admin.charts.p95Axis')}</text>
            {(requestMax > 1 ? [0, requestMax / 2, requestMax] : [0, 1]).map((v) => (
              <Gridline key={v} y={requestY(v)} width={width} label={number.format(v)} below={v === requestMax} />
            ))}
            {[0, latencyMax].map((v) => (
              <Gridline key={v} y={latencyY(v)} width={width} label={number.format(v)} below={v === latencyMax} />
            ))}
            {ticks.map((i, k) => (
              <text
                key={i}
                x={tickCount === 1 ? center(i) : k === 0 ? LEFT : k === tickCount - 1 ? width - RIGHT : center(i)}
                y={250}
                textAnchor={tickCount === 1 ? 'middle' : k === 0 ? 'start' : k === tickCount - 1 ? 'end' : 'middle'}
              >
                {label(points[i]!)}
              </text>
            ))}
          </g>
          {active !== null ? (
            <rect
              x={LEFT + step * active}
              y={REQUESTS.top - 4}
              width={Math.max(step, 2)}
              height={LATENCY.bottom - REQUESTS.top + 4}
              className="fill-paper-deep"
            />
          ) : null}
          {points.map((p, i) => {
            let top = REQUESTS.bottom
            return (
              <g key={`${range} ${p.bucket}`} className="vedute-chart-rise" style={{ transformOrigin: `0 ${REQUESTS.bottom}px` }}>
                {SERIES.map((series) => {
                  const value = series.value(p)
                  if (value <= 0) return null
                  // 很少的失敗也要看得到
                  const height = Math.max(REQUESTS.bottom - requestY(value), 1.5)
                  top -= height
                  return (
                    <rect
                      key={series.key}
                      x={center(i) - barWidth / 2}
                      y={top}
                      width={barWidth}
                      height={height}
                      className={series.fill}
                    />
                  )
                })}
              </g>
            )
          })}
          <path key={range} data-chart-mark="" d={line} className="vedute-chart-reveal fill-none stroke-ink" strokeWidth={1.5} strokeLinejoin="round" strokeLinecap="round" />
          {active !== null && activeLatency !== null ? (
            <circle cx={center(active)} cy={latencyY(activeLatency)} r={4} className="fill-ink stroke-surface" strokeWidth={2} />
          ) : null}
        </svg>
      </div>

      <ul className="flex flex-wrap gap-x-4 gap-y-1">
        {SERIES.map((series) => (
          <li key={series.key} className="type-note inline-flex items-center gap-1.5 text-ink-soft">
            <span aria-hidden="true" className={cn('size-2.5 shrink-0', series.swatch)} />
            {t(series.label)}
          </li>
        ))}
        <li className="type-note inline-flex items-center gap-1.5 text-ink-soft">
          <span aria-hidden="true" className="h-0.5 w-3 shrink-0 bg-ink" />
          {t('admin.health.p95')}
        </li>
      </ul>

      <Expand open={tableOpen}>
        <div
          id={tableId}
          role="region"
          aria-label={t('admin.charts.table')}
          tabIndex={0}
          className="max-h-56 overflow-auto border-t border-ink-faint focus-visible:outline-2 focus-visible:outline-chalk"
        >
          <table aria-label={t('admin.charts.requestTrendTitle')} className="type-note w-full text-right tabular-nums">
            <thead className="sticky top-0 bg-surface">
              <tr>
                <th scope="col" className="py-1.5 text-left">{t('admin.charts.time')}</th>
                <th scope="col" className="px-2 py-1.5">{t('admin.health.requests')}</th>
                <th scope="col" className="px-2 py-1.5">{t('admin.charts.okShort')}</th>
                <th scope="col" className="px-2 py-1.5">4xx</th>
                <th scope="col" className="px-2 py-1.5">5xx</th>
                <th scope="col" className="py-1.5 pl-2">{t('admin.charts.p95Axis')}</th>
              </tr>
            </thead>
            <tbody>
              {points.map((p) => {
                const ms = latency(p)
                return (
                  <tr key={p.bucket} className="border-t border-ink-faint">
                    <th scope="row" className="whitespace-nowrap py-1.5 text-left font-normal">{label(p)}</th>
                    <td className="px-2 py-1.5">{number.format(p.total)}</td>
                    <td className="px-2 py-1.5">{number.format(p.status_2xx + p.status_3xx)}</td>
                    <td className="px-2 py-1.5">{number.format(p.status_4xx)}</td>
                    <td className="px-2 py-1.5">{number.format(p.status_5xx)}</td>
                    <td className="py-1.5 pl-2">{ms === null ? '–' : number.format(ms)}</td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      </Expand>
    </div>
  )
}

function Gridline({ y, width, label, below }: { y: number; width: number; label: string; below: boolean }) {
  return (
    <>
      <line x1={LEFT} x2={width - RIGHT} y1={y} y2={y} className="stroke-ink-faint" strokeWidth={0.75} />
      <text x={LEFT - 6} y={y + (below ? 9 : 4)} textAnchor="end">{label}</text>
    </>
  )
}
