import { useState } from 'react'
import { BookOpen } from 'lucide-react'
import { cn } from 'cn'
import { Skeleton } from './skeleton'

export type BookCoverSize = 'sm' | 'md' | 'lg'

const sizeMap: Record<BookCoverSize, { box: string; spine: string; icon: number }> = {
  sm: { box: 'h-11 w-8', spine: 'left-0.75', icon: 14 },
  md: { box: 'h-19.5 w-14', spine: 'left-1.5', icon: 20 },
  lg: { box: 'h-39 w-28', spine: 'left-3', icon: 32 },
}

/** 淡彩書皮：只是裝飾，和狀態顏色的意義無關；不用紅，紅粉筆留給標記。 */
const tints = [
  'border-caeruleum/50 bg-caeruleum-wash text-caeruleum',
  'border-ochra/50 bg-ochra-wash text-ochra',
  'border-aerugo/50 bg-aerugo-wash text-aerugo',
] as const

const tintOf = (seed: string) =>
  tints[Array.from(seed).reduce((sum, char) => (sum * 31 + char.charCodeAt(0)) % 9973, 7) % tints.length]

export type BookCoverProps = {
  size?: BookCoverSize
  src?: string | null
  alt?: string
  placeholderLabel?: string
  /** 沒有封面圖時依這個值固定配一色；同一部作品給同一個值（作品 id）。不給就是紙色。 */
  tintSeed?: string
  className?: string
}

export function BookCover({
  size = 'sm',
  src,
  alt = '',
  placeholderLabel,
  tintSeed,
  className,
}: BookCoverProps) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null)
  const showImage = Boolean(src) && failedSrc !== src
  const dims = sizeMap[size]

  if (showImage && src) {
    return (
      <div
        data-vedute-book-cover=""
        data-size={size}
        className={cn(
          'relative shrink-0 overflow-hidden rounded-sm border border-ink-faint bg-paper-deep',
          dims.box,
          className,
        )}
      >
        <img
          src={src}
          alt={alt}
          loading="lazy"
          decoding="async"
          referrerPolicy="no-referrer"
          onError={() => setFailedSrc(src)}
          onLoad={(event) => {
            const { naturalWidth, naturalHeight } = event.currentTarget
            if (naturalWidth === 1 || naturalHeight === 1) setFailedSrc(src)
          }}
          className="size-full object-cover"
        />
      </div>
    )
  }

  return (
    <div
      data-vedute-book-cover=""
      data-size={size}
      data-placeholder="true"
      aria-hidden={placeholderLabel ? undefined : true}
      className={cn(
        'relative flex shrink-0 flex-col items-center justify-center gap-1 overflow-hidden rounded-sm border',
        tintSeed ? tintOf(tintSeed) : 'border-ink-faint bg-paper-deep text-ink-soft',
        dims.box,
        className,
      )}
    >
      <span
        aria-hidden="true"
        className={cn('pointer-events-none absolute inset-y-0 w-px', tintSeed ? 'bg-current opacity-50' : 'bg-ink-faint', dims.spine)}
      />
      <BookOpen size={dims.icon} strokeWidth={1.5} absoluteStrokeWidth aria-hidden="true" />
      {size === 'lg' && placeholderLabel && (
        <span className="type-note whitespace-nowrap text-ink-soft">{placeholderLabel}</span>
      )}
    </div>
  )
}

export function BookCoverSkeleton({
  size = 'sm',
  className,
}: {
  size?: BookCoverSize
  className?: string
}) {
  return <Skeleton className={cn('shrink-0 rounded-sm', sizeMap[size].box, className)} />
}
