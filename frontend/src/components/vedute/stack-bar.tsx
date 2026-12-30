import { useRef, type ReactNode } from 'react'
import { cn } from 'cn'
import { useBarMotion } from './chart-motion'
import { stackBarProportions } from './scales'
import { Skeleton } from './skeleton'

export type StackBarTone =
  | 'caeruleum' | 'ochra' | 'aerugo' | 'error' | 'neutral' | 'track'
  /** 斜線紋：類別比顏色多時，重複用同一色也分得出來 */
  | 'caeruleum-hatch' | 'ochra-hatch' | 'aerugo-hatch' | 'ink-hatch'

export type StackBarSegment = {
  label: string
  value: number
  valueLabel?: ReactNode
  tone?: StackBarTone
}

const DEFAULT_TONES: readonly StackBarTone[] = ['caeruleum', 'ochra', 'aerugo', 'neutral']

function toneClass(tone: StackBarTone, onPaper: boolean): string {
  switch (tone) {
    case 'caeruleum':
      return 'bg-caeruleum'
    case 'ochra':
      return onPaper ? 'bg-ochra-graphic-deep' : 'bg-ochra-graphic'
    case 'aerugo':
      return 'bg-aerugo'
    case 'error':
      return 'bg-error'
    case 'neutral':
      return 'bg-ink-faint'
    case 'track':
      return 'bg-caeruleum-wash'
    case 'caeruleum-hatch':
      return 'hatch text-caeruleum'
    case 'ochra-hatch':
      return onPaper ? 'hatch text-ochra-graphic-deep' : 'hatch text-ochra-graphic'
    case 'aerugo-hatch':
      return 'hatch text-aerugo'
    case 'ink-hatch':
      return 'hatch text-ink-soft'
  }
}

export type StackBarProps = {
  segments: readonly StackBarSegment[]
  size?: 'md' | 'sm'
  showLegend?: boolean
  onPaper?: boolean
  emptyLabel?: string
  ariaLabel?: string
  className?: string
}

export function StackBar({
  segments,
  size = 'md',
  showLegend = true,
  onPaper = false,
  emptyLabel,
  ariaLabel,
  className,
}: StackBarProps) {
  const bar = useRef<HTMLDivElement>(null)
  useBarMotion(bar)
  const proportions = stackBarProportions(segments.map((s) => s.value))
  const hasData = proportions.some((p) => p > 0)
  const barHeight = size === 'sm' ? 'h-2' : 'h-2.5'
  const emptyTrack = size === 'sm' ? 'bg-caeruleum-wash' : 'bg-paper-deep'

  const resolved = segments.map((segment, index) => ({
    ...segment,
    tone: segment.tone ?? DEFAULT_TONES[index] ?? 'neutral',
    percent: proportions[index] ?? 0,
  }))

  return (
    <div
      data-vedute-stack-bar=""
      data-size={size}
      role={showLegend ? 'group' : 'img'}
      aria-label={ariaLabel}
      className={cn('flex w-full flex-col gap-2.5', className)}
    >
      <div
        ref={bar}
        aria-hidden="true"
        // Figma E12：各段之間留 2px 紙色空隙；用 flex-grow 依比例分配，扣掉空隙後仍剛好填滿
        className={cn('flex w-full gap-0.5 overflow-hidden', barHeight, hasData ? 'vedute-chart-reveal' : emptyTrack)}
      >
        {hasData &&
          resolved.map((segment, index) =>
            segment.percent > 0 ? (
              <div
                key={`${segment.label}-${index}`}
                data-vedute-segment=""
                data-tone={segment.tone}
                style={{ flexGrow: segment.percent }}
                className={cn('h-full min-w-px basis-0', toneClass(segment.tone, onPaper))}
              />
            ) : null,
          )}
      </div>

      {!hasData && emptyLabel && (
        <p className="type-note text-ink-soft">{emptyLabel}</p>
      )}

      {showLegend && resolved.length > 0 && (
        <ul className="m-0 flex list-none flex-wrap items-center gap-x-3.5 gap-y-1.5 p-0">
          {resolved.map((segment, index) => (
            <li
              key={`${segment.label}-${index}`}
              // 長標籤換行時，色塊與數字對齊第一行
              className="type-note inline-flex min-w-0 items-baseline gap-1.5 text-ink-soft"
            >
              <span
                aria-hidden="true"
                className={cn('size-2.5 shrink-0', toneClass(segment.tone, onPaper))}
              />
              <span className="min-w-0 wrap-anywhere">{segment.label}</span>
              <span className="shrink-0">{segment.valueLabel ?? segment.value}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

export function StackBarSkeleton({
  size = 'md',
  showLegend = true,
  legendCount = 3,
  className,
}: {
  size?: 'md' | 'sm'
  showLegend?: boolean
  legendCount?: number
  className?: string
}) {
  return (
    <div className={cn('flex w-full flex-col gap-2.5', className)}>
      <Skeleton className={cn('w-full rounded-none', size === 'sm' ? 'h-2' : 'h-2.5')} />
      {showLegend && (
        <div className="flex flex-wrap gap-x-3.5 gap-y-1.5">
          {Array.from({ length: legendCount }, (_, i) => (
            <Skeleton key={i} className="h-4 w-20" />
          ))}
        </div>
      )}
    </div>
  )
}
