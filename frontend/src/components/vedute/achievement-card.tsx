import { useRef, useState, type CSSProperties } from 'react'
import { CircleCheck, Trophy } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { useInView } from '@/lib/use-in-view'
import { usePlayback } from '@/lib/use-playback'
import { Button } from './button'
import { Skeleton } from './skeleton'
import './achievement-card.css'

type Badge = { src?: string }
type Place = 'left' | 'front' | 'right'

/** The badge changes in 0.6 s; the gleam has passed by the end. */
const UNLOCK_MS = 1300

type AchievementLevel = {
  badge: Badge
  /** Leave out for an achievement with a single level. */
  label?: string
  unlocked: boolean
  statusLabel: string
  reward?: string
}

type AchievementCardProps = {
  /** Decorative; the name, level and state are always written out. */
  badge: Badge
  /** Badges of the other levels, which show from behind the first one. */
  behind: { left?: Badge; right?: Badge }
  title: string
  unlocked: boolean
  /** Read before the status where the check alone says that the badge is unlocked. */
  statusPrefix?: string
  statusLabel: string
  value: number
  total: number
  /** The rest opens in a dialog. */
  description: string
  levels: AchievementLevel[]
  closeLabel: string
  /** Changes the front badge from this one, once, when the card comes into view. */
  unlock?: { from: Badge; fromLocked: boolean; delayMs: number }
}

/** An achievement without artwork (added by an administrator) shows a trophy. */
function BadgePicture({ src, place }: Badge & { place?: Place }) {
  return src
    ? <img src={src} alt="" className="vedute-achievement-badge" data-place={place} />
    : <span className="vedute-achievement-badge" data-fallback="" data-place={place} aria-hidden="true"><Trophy /></span>
}

export function AchievementCard({
  badge, behind, title, unlocked, statusPrefix, statusLabel, value, total, description, levels, closeLabel, unlock,
}: AchievementCardProps) {
  const picture = useRef<HTMLSpanElement>(null)
  const [done, setDone] = useState(false)
  const changing = unlock && !done ? unlock : undefined
  const playing = useInView(picture, changing !== undefined) && changing !== undefined
  usePlayback(playing, () => setDone(true), UNLOCK_MS + (unlock?.delayMs ?? 0))

  return (
    <Dialog.Root>
      <article className="vedute-achievement-card" data-unlocked={unlocked ? '' : undefined}
        data-unlocking={changing && (playing ? 'playing' : 'waiting')}
        data-from-locked={changing?.fromLocked ? '' : undefined}
        style={changing && { '--delay': `${changing.delayMs}ms` } as CSSProperties}>
        <span className="vedute-achievement-badges">
          {behind.left && <BadgePicture {...behind.left} place="left" />}
          {behind.right && <BadgePicture {...behind.right} place="right" />}
          {changing ? (
            <span ref={picture} className="vedute-achievement-badge vedute-achievement-change" data-place="front"
              data-gleam={badge.src ? '' : undefined}
              style={badge.src ? { '--badge': `url("${badge.src}")` } as CSSProperties : undefined}>
              <BadgePicture {...changing.from} />
              <BadgePicture {...badge} />
            </span>
          ) : <BadgePicture {...badge} place="front" />}
        </span>
        <h3 className="type-body-strong w-full wrap-break-word lg:type-h3">
          <Dialog.Trigger className="vedute-achievement-open">{title}</Dialog.Trigger>
        </h3>
        <p className={unlocked ? 'type-note text-ochra' : 'type-note text-ink-soft'}>
          {unlocked && <CircleCheck className="mr-1 inline size-4 align-text-bottom" aria-hidden="true" />}
          {statusPrefix && <span className="sr-only">{statusPrefix}</span>}
          <span>{statusLabel}</span>
        </p>
        {/* The status says the same in words. */}
        <progress className="vedute-achievement-progress" value={value} max={total} aria-hidden="true" />
      </article>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-ink/48" />
        <Dialog.Content className="fixed inset-x-6 top-1/2 z-50 mx-auto flex max-h-svh max-w-md -translate-y-1/2 flex-col gap-4 overflow-auto rounded-sm border border-ink bg-surface p-5 text-ink outline-none md:p-7">
          <Dialog.Title className="type-h2 wrap-anywhere">{title}</Dialog.Title>
          <Dialog.Description className="type-body text-ink-soft">{description}</Dialog.Description>
          <ul className="divide-y divide-ink-faint border-y border-ink-faint">
            {levels.map((level, index) => (
              <li key={index} className="flex items-center gap-3 py-3">
                <BadgePicture {...level.badge} />
                <div className="min-w-0 flex-1">
                  {level.label && <p className="type-body-strong">{level.label}</p>}
                  <p className={level.unlocked ? 'type-note text-ochra' : 'type-note text-ink-soft'}>{level.statusLabel}</p>
                </div>
                {level.reward && <span className="type-note shrink-0 text-ochra">{level.reward}</span>}
              </li>
            ))}
          </ul>
          <Dialog.Close asChild>
            <Button variant="quiet" className="md:self-end">{closeLabel}</Button>
          </Dialog.Close>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

export function AchievementCardSkeleton() {
  return (
    <div className="vedute-achievement-card" data-skeleton="">
      <Skeleton className="vedute-achievement-badges" />
      <Skeleton className="h-6 w-24 max-w-full" />
      <Skeleton className="h-5 w-20 max-w-full" />
      <Skeleton className="h-2 w-full" />
    </div>
  )
}
