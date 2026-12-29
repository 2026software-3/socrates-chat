import { cn } from 'cn'
import { Skeleton } from './skeleton'

export type StampTone = 'paper' | 'aerugo' | 'ochra' | 'caeruleum'
export type StampSize = 'responsive' | 'md' | 'sm'

const toneStyles: Record<StampTone, { box: string; prefix: string; numeral: string }> = {
  paper: {
    box: 'border-ink bg-paper',
    prefix: 'text-ink-soft',
    numeral: 'text-ink',
  },
  aerugo: {
    box: 'border-aerugo bg-aerugo-wash',
    prefix: 'text-aerugo',
    numeral: 'text-aerugo',
  },
  ochra: {
    box: 'border-ochra bg-ochra-wash',
    prefix: 'text-ochra',
    numeral: 'text-ochra',
  },
  caeruleum: {
    box: 'border-caeruleum bg-caeruleum-wash',
    prefix: 'text-caeruleum',
    numeral: 'text-caeruleum',
  },
}

const sizeStyles: Record<
  StampSize,
  { box: string; prefix: string; numeral: string }
> = {
  // 目錄列的印章：手機也用 64，比右側兩行文字（54～60）略大並垂直置中（2026-12-21）。
  responsive: {
    box: 'size-16',
    prefix: 'type-stamp-label-md',
    numeral: 'type-stamp-numeral-md',
  },
  md: {
    box: 'size-16',
    prefix: 'type-stamp-label-md',
    numeral: 'type-stamp-numeral-md',
  },
  sm: {
    box: 'size-12',
    prefix: 'type-stamp-label-sm',
    numeral: 'type-stamp-numeral-sm',
  },
}

/** ΠΙΝ. 對話（πίναξ，圖版）、ΖΗΤ. 題目（ζήτημα）、ΠΡΑΞ. 活動（πρᾶξις）、ΤΑΞΙΣ 教室（τάξις）。QVAEST. 只剩 features/classrooms 在用，顯示成 ΖΗΤ. */
export type StampPrefix = 'ΠΙΝ.' | 'ΖΗΤ.' | 'ΠΡΑΞ.' | 'ΤΑΞΙΣ' | 'QVAEST.'

export type StampProps = {
  prefix: StampPrefix
  numeral: string | number
  tone?: StampTone
  size?: StampSize
  ariaLabel?: string
  className?: string
}

export function Stamp({
  prefix,
  numeral,
  tone = 'paper',
  size = 'responsive',
  ariaLabel,
  className,
}: StampProps) {
  const palette = toneStyles[tone]
  const sizing = sizeStyles[size]

  return (
    <div
      data-vedute-stamp=""
      data-tone={tone}
      data-size={size}
      role={ariaLabel ? 'img' : undefined}
      aria-label={ariaLabel}
      aria-hidden={ariaLabel ? undefined : true}
      className={cn(
        'vedute-stamp relative flex shrink-0 flex-col items-center justify-center overflow-hidden rounded-none border select-none',
        palette.box,
        sizing.box,
        className,
      )}
    >
      <span
        className={cn(
          'whitespace-nowrap',
          sizing.prefix,
          palette.prefix,
        )}
      >
        {prefix === 'QVAEST.' ? 'ΖΗΤ.' : prefix}
      </span>
      <span className={cn('whitespace-nowrap', sizing.numeral, palette.numeral)}>
        {numeral}
      </span>
    </div>
  )
}

export function StampSkeleton({
  size = 'responsive',
  className,
}: {
  size?: StampSize
  className?: string
}) {
  return (
    <Skeleton
      className={cn('shrink-0 rounded-none', sizeStyles[size].box, className)}
    />
  )
}
