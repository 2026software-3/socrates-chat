import { useMemo, useRef, useState } from 'react'
import { Link } from 'react-router'
import { cn } from 'cn'
import { useChartMotion } from '@/components/vedute/chart-motion'
import type { Period } from '@/features/admin/diagnostics-model'
import type { ServiceStatus, StatusEvent } from '@/features/admin/service-health-model'
import { useI18n, useT } from '@/i18n'

export type ChartTone = 'aerugo' | 'caeruleum' | 'ochra' | 'error' | 'neutral'

const FILL_CLASS: Record<ChartTone, string> = {
  aerugo: 'fill-aerugo',
  caeruleum: 'fill-caeruleum',
  ochra: 'fill-ochra-graphic',
  error: 'fill-error',
  neutral: 'fill-ink-faint',
}

const BG_CLASS: Record<ChartTone, string> = {
  aerugo: 'bg-aerugo',
  caeruleum: 'bg-caeruleum',
  ochra: 'bg-ochra-graphic',
  error: 'bg-error',
  neutral: 'bg-ink-faint',
}

export type TimeSeriesStackSegment = {
  key: string
  label: string
  value: number
  tone: ChartTone
}

export type TimeSeriesPoint = {
  bucket: string
  total: number
  segments?: TimeSeriesStackSegment[]
  overlayValue?: number
}

export function TimeSeriesBarChart({
  points,
  bucket,
  range = 0,
  ariaLabel,
  emptyLabel,
  singleTone = 'caeruleum',
  overlayLabel,
  overlayUnit = 'ms',
  height = 120,
}: {
  points: TimeSeriesPoint[]
  bucket: 'hour' | 'day'
  /** The period on show: another period draws a new chart, a refresh of the same one moves the bars. */
  range?: number
  ariaLabel: string
  emptyLabel?: string
  singleTone?: ChartTone
  overlayLabel?: string
  overlayUnit?: string
  height?: number
}) {
  const t = useT()
  const { lang } = useI18n()
  const [selectedIndex, setSelectedIndex] = useState<number | null>(null)
  const chart = useRef<SVGSVGElement>(null)
  useChartMotion(chart, range)

  const number = useMemo(() => new Intl.NumberFormat(lang), [lang])
  const axisFmt = useMemo(
    () =>
      bucket === 'hour'
        ? new Intl.DateTimeFormat(lang, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })
        : new Intl.DateTimeFormat(lang, { month: 'numeric', day: 'numeric' }),
    [lang, bucket],
  )

  const peak = useMemo(() => Math.max(...points.map((p) => p.total), 0), [points])
  const overlayPeak = useMemo(
    () => Math.max(...points.map((p) => p.overlayValue ?? 0), 0),
    [points],
  )

  if (points.length === 0 || (peak === 0 && overlayPeak === 0)) {
    return emptyLabel ? <p className="type-note text-ink-soft">{emptyLabel}</p> : null
  }

  const chartHeight = height
  const barWidth = 10
  const gap = 2
  const viewWidth = Math.max(points.length * (barWidth + gap), 10)
  const effectivePeak = Math.max(peak, 1)
  const effectiveOverlayPeak = Math.max(overlayPeak, 1)

  const legendItems = points.find((p) => p.segments && p.segments.length > 0)?.segments ?? []
  const activePoint =
    selectedIndex !== null && selectedIndex >= 0 && selectedIndex < points.length
      ? points[selectedIndex]
      : null

  const overlayCoords =
    overlayLabel && overlayPeak > 0
      ? points.map((p, i) => {
          const x = i * (barWidth + gap) + barWidth / 2
          const val = p.overlayValue ?? 0
          const y = chartHeight - 2 - (val / effectiveOverlayPeak) * (chartHeight - 10)
          return `${x.toFixed(1)},${y.toFixed(1)}`
        })
      : null

  const first = points[0]
  const mid = points[Math.floor(points.length / 2)]
  const last = points[points.length - 1]

  return (
    <div className="space-y-2" onMouseLeave={() => setSelectedIndex(null)}>
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <span className="type-note text-ink-soft tabular-nums">
          {t('admin.charts.peak', { peak: number.format(peak) })}
          {overlayLabel && overlayPeak > 0
            ? ` · ${overlayLabel} ${t('admin.charts.peak', { peak: `${number.format(overlayPeak)} ${overlayUnit}` })}`
            : ''}
        </span>
        {activePoint ? (
          <span className="type-note text-ink tabular-nums" role="status" aria-live="polite">
            <time dateTime={activePoint.bucket}>{axisFmt.format(new Date(activePoint.bucket))}</time>
            {' — '}
            {number.format(activePoint.total)}
            {activePoint.segments?.length
              ? ` (${activePoint.segments
                  .filter((s) => s.value > 0)
                  .map((s) => `${s.label} ${number.format(s.value)}`)
                  .join(' / ') || '0'})`
              : ''}
            {overlayLabel && activePoint.overlayValue !== undefined
              ? ` · ${overlayLabel} ${number.format(activePoint.overlayValue)} ${overlayUnit}`
              : ''}
          </span>
        ) : null}
      </div>

      <div className="flex items-stretch gap-2">
        <div
          aria-hidden="true"
          className="type-note flex shrink-0 flex-col justify-between text-right text-ink-soft tabular-nums"
        >
          <span>{number.format(peak)}</span>
          <span>{number.format(Math.round(peak / 2))}</span>
          <span>0</span>
        </div>

        <svg
          ref={chart}
          viewBox={`0 0 ${viewWidth} ${chartHeight}`}
          preserveAspectRatio="none"
          className="h-28 w-full flex-1 overflow-visible"
          role="img"
          focusable="false"
          aria-label={ariaLabel}
        >
          <line
            x1="0"
            y1="2"
            x2={viewWidth}
            y2="2"
            className="stroke-ink-faint"
            strokeDasharray="2 3"
            strokeWidth="0.75"
          />
          <line
            x1="0"
            y1={chartHeight / 2}
            x2={viewWidth}
            y2={chartHeight / 2}
            className="stroke-ink-faint"
            strokeDasharray="2 3"
            strokeWidth="0.75"
          />
          <line
            x1="0"
            y1={chartHeight - 1}
            x2={viewWidth}
            y2={chartHeight - 1}
            className="stroke-ink-faint"
            strokeWidth="1"
          />

          {points.map((point, index) => {
            const x = index * (barWidth + gap)
            const totalHeight =
              point.total > 0 ? Math.max((point.total / effectivePeak) * (chartHeight - 6), 2) : 0
            const isSelected = selectedIndex === index

            let yCursor = chartHeight - 1
            const stackedRects = point.segments?.length
              ? point.segments.map((seg) => {
                  if (seg.value <= 0 || point.total <= 0) return null
                  const segHeight = Math.max((seg.value / point.total) * totalHeight, 1)
                  yCursor -= segHeight
                  return (
                    <rect
                      key={seg.key}
                      x={x}
                      y={yCursor}
                      width={barWidth}
                      height={segHeight}
                      className={FILL_CLASS[seg.tone]}
                    />
                  )
                })
              : null

            return (
              <g
                key={`${range} ${point.bucket}`}
                data-testid={`ts-bar-${index}`}
                onMouseEnter={() => setSelectedIndex(index)}
                className="vedute-chart-rise cursor-pointer"
                style={{ transformOrigin: `0 ${chartHeight - 1}px` }}
              >
                <title>{`${axisFmt.format(new Date(point.bucket))}: ${number.format(point.total)}`}</title>
                <rect
                  x={x}
                  y={0}
                  width={barWidth}
                  height={chartHeight}
                  className={isSelected ? 'fill-paper-deep' : 'fill-transparent'}
                />
                {stackedRects ??
                  (totalHeight > 0 ? (
                    <rect
                      x={x}
                      y={chartHeight - 1 - totalHeight}
                      width={barWidth}
                      height={totalHeight}
                      className={FILL_CLASS[singleTone]}
                    />
                  ) : null)}
              </g>
            )
          })}

          {overlayCoords && overlayCoords.length > 1 ? (
            <polyline
              key={range}
              data-chart-mark=""
              fill="none"
              points={overlayCoords.join(' ')}
              className="vedute-chart-reveal stroke-caeruleum"
              strokeWidth="1.5"
              vectorEffect="non-scaling-stroke"
            />
          ) : null}
        </svg>
      </div>

      <div
        aria-hidden="true"
        className="type-note flex items-center justify-between gap-2 text-ink-soft tabular-nums"
      >
        <span>{first ? axisFmt.format(new Date(first.bucket)) : ''}</span>
        {points.length > 2 && mid ? <span>{axisFmt.format(new Date(mid.bucket))}</span> : null}
        <span>{last && points.length > 1 ? axisFmt.format(new Date(last.bucket)) : ''}</span>
      </div>

      {legendItems.length > 0 || overlayLabel ? (
        <ul className="m-0 flex list-none flex-wrap items-center gap-x-4 gap-y-1 p-0">
          {legendItems.map((seg) => (
            <li key={seg.key} className="type-note inline-flex items-center gap-1.5 text-ink-soft">
              <span aria-hidden="true" className={cn('size-2.5 shrink-0', BG_CLASS[seg.tone])} />
              <span>{seg.label}</span>
            </li>
          ))}
          {overlayLabel ? (
            <li className="type-note inline-flex items-center gap-1.5 text-ink-soft">
              <span aria-hidden="true" className="h-0.5 w-3 shrink-0 bg-caeruleum" />
              <span>{overlayLabel}</span>
            </li>
          ) : null}
        </ul>
      ) : null}
    </div>
  )
}

type SlotStatus = 'healthy' | 'degraded' | 'unhealthy' | 'unknown'

const SLOT_COUNT: Record<Period, number> = { '24h': 24, '7d': 28, '30d': 30 }
const PERIOD_MS: Record<Period, number> = {
  '24h': 24 * 3_600_000,
  '7d': 7 * 24 * 3_600_000,
  '30d': 30 * 24 * 3_600_000,
}

const SLOT_FILL: Record<SlotStatus, string> = {
  healthy: 'fill-aerugo',
  degraded: 'fill-ochra-graphic',
  unhealthy: 'fill-error',
  unknown: 'fill-paper-deep',
}

export function UptimeTimelineStrip({
  period,
  status,
  statusSince,
  events,
  historyAvailable,
}: {
  period: Period
  status: ServiceStatus
  statusSince: string | null
  events: StatusEvent[]
  historyAvailable: boolean
}) {
  const t = useT()
  const { lang } = useI18n()
  const [selectedSlot, setSelectedSlot] = useState<number | null>(null)
  const dateFmt = useMemo(
    () =>
      period === '24h'
        ? new Intl.DateTimeFormat(lang, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })
        : new Intl.DateTimeFormat(lang, { month: 'numeric', day: 'numeric' }),
    [lang, period],
  )

  const slots = useMemo(() => {
    const count = SLOT_COUNT[period]
    const now = Date.now()
    const windowMs = PERIOD_MS[period]
    const start = now - windowMs
    const step = windowMs / count
    const sorted = [...events]
      .map((e) => ({ at: Date.parse(e.occurred_at), status: e.status }))
      .filter((e) => !Number.isNaN(e.at))
      .sort((a, b) => a.at - b.at)

    if (sorted.length === 0 && (status === 'healthy' || status === 'unhealthy') && statusSince) {
      const sinceMs = Date.parse(statusSince)
      if (!Number.isNaN(sinceMs)) {
        sorted.push({ at: sinceMs, status })
      }
    }

    return Array.from({ length: count }, (_, i) => {
      const slotStart = start + i * step
      const slotEnd = slotStart + step
      let stateAtStart: 'healthy' | 'unhealthy' | null = null
      let sawHealthy = false
      let sawUnhealthy = false
      for (const ev of sorted) {
        if (ev.at <= slotStart) {
          stateAtStart = ev.status
        } else if (ev.at <= slotEnd) {
          if (ev.status === 'healthy') sawHealthy = true
          else sawUnhealthy = true
        }
      }
      if (stateAtStart === 'healthy') sawHealthy = true
      if (stateAtStart === 'unhealthy') sawUnhealthy = true
      const slotStatus: SlotStatus =
        sawHealthy && sawUnhealthy
          ? 'degraded'
          : sawUnhealthy
            ? 'unhealthy'
            : sawHealthy
              ? 'healthy'
              : 'unknown'
      return {
        index: i,
        start: slotStart,
        end: slotEnd,
        status: slotStatus,
      }
    })
  }, [events, period, status, statusSince])

  if (!historyAvailable && events.length === 0) return null

  const slotLabel = (s: SlotStatus) => {
    switch (s) {
      case 'healthy':
        return t('admin.services.state.healthy')
      case 'degraded':
        return t('admin.health.overall.degraded')
      case 'unhealthy':
        return t('admin.services.state.unhealthy')
      case 'unknown':
        return t('admin.services.state.no_data')
    }
  }

  const active = selectedSlot !== null ? slots[selectedSlot] : undefined

  const lastSlot = slots.at(-1)
  return (
    <div className="space-y-1.5" onMouseLeave={() => setSelectedSlot(null)}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="type-note text-ink-soft">{t('admin.services.timeline')}</span>
        {active ? (
          <span className="type-note text-ink tabular-nums" role="status" aria-live="polite">
            {dateFmt.format(new Date(active.start))} – {dateFmt.format(new Date(active.end))}:{' '}
            {slotLabel(active.status)}
          </span>
        ) : null}
      </div>
      <svg
        viewBox={`0 0 ${slots.length * 10} 12`}
        preserveAspectRatio="none"
        className="block h-3 w-full"
        role="img"
        focusable="false"
        aria-label={t('admin.services.timeline')}
      >
        {slots.map((slot) => (
          <g
            key={slot.index}
            data-testid={`uptime-slot-${slot.index}`}
            onMouseEnter={() => setSelectedSlot(slot.index)}
            className="cursor-pointer"
          >
            <title>
              {`${dateFmt.format(new Date(slot.start))} – ${dateFmt.format(new Date(slot.end))}: ${slotLabel(slot.status)}`}
            </title>
            <rect
              x={slot.index * 10}
              y="0"
              width="8.5"
              height="12"
              rx="1"
              className={SLOT_FILL[slot.status]}
            />
          </g>
        ))}
      </svg>
      <div aria-hidden="true" className="type-note flex justify-between text-ink-soft tabular-nums">
        <span>{slots[0] ? dateFmt.format(new Date(slots[0].start)) : ''}</span>
        <span>{lastSlot ? dateFmt.format(new Date(lastSlot.end)) : ''}</span>
      </div>
    </div>
  )
}

export type BreakdownBarItem = {
  key: string
  label: string
  sublabel?: string
  count: number
  tone: ChartTone
  to: string
}

export function HorizontalBreakdownChart({
  items,
  emptyLabel,
}: {
  items: BreakdownBarItem[]
  emptyLabel: string
}) {
  const { lang } = useI18n()
  const number = useMemo(() => new Intl.NumberFormat(lang), [lang])
  const percent = useMemo(
    () => new Intl.NumberFormat(lang, { style: 'percent', maximumFractionDigits: 1 }),
    [lang],
  )
  const total = useMemo(() => items.reduce((sum, item) => sum + item.count, 0), [items])
  const max = useMemo(() => Math.max(...items.map((item) => item.count), 1), [items])

  if (items.length === 0 || total === 0) {
    return <p className="type-note text-ink-soft">{emptyLabel}</p>
  }

  return (
    <ul className="space-y-3">
      {items.map((item) => {
        const widthPct = Math.max((item.count / max) * 100, 2)
        const share = total > 0 ? item.count / total : 0
        return (
          <li key={item.key}>
            <Link
              to={item.to}
              className="group block space-y-1 no-underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-chalk"
            >
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <span className="type-body text-ink group-hover:text-chalk group-hover:underline">
                  {item.label}
                  {item.sublabel ? (
                    <span className="type-note ml-2 text-ink-soft">{item.sublabel}</span>
                  ) : null}
                </span>
                <span className="type-note text-ink-soft tabular-nums">
                  {number.format(item.count)} ({percent.format(share)})
                </span>
              </div>
              <div className="h-2 w-full bg-paper-deep">
                <div
                  className={cn('vedute-chart-length h-full', BG_CLASS[item.tone])}
                  style={{ width: `${widthPct.toFixed(1)}%` }}
                />
              </div>
            </Link>
          </li>
        )
      })}
    </ul>
  )
}
