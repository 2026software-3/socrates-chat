import { useRef, useState, type CSSProperties } from 'react'
import { CircleCheck, Trophy } from 'lucide-react'
import { useInView } from '@/lib/use-in-view'
import { usePlayback } from '@/lib/use-playback'
import { Skeleton } from './skeleton'
import './achievement-card.css'

type Badge = { src?: string }

/** The badge changes in 0.6 s; the gleam has passed by the end. */
const UNLOCK_MS = 1300

type AchievementCardProps = {
  /** Decorative; the name, level and state are always written out. */
  badge: Badge
  title: string
  description: string
  reward: string
  unlocked: boolean
  statusLabel: string
  /** What the next level still needs; leave out when nothing is left to reach. */
  progress?: string
  /** Leave out for an achievement with a single level. */
  levels?: { badge: Badge; label: string; statusLabel: string }[]
  /** Changes the badge from this one, once, when the card comes into view. */
  unlock?: { from: Badge; fromLocked: boolean; delayMs: number }
}

/** An achievement without artwork (added by an administrator) shows a trophy. */
function BadgePicture({ src }: Badge) {
  return src
    ? <img src={src} alt="" className="vedute-achievement-badge" />
    : <span className="vedute-achievement-badge" data-fallback="" aria-hidden="true"><Trophy /></span>
}

export function AchievementCard({ badge, title, description, reward, unlocked, statusLabel, progress, levels, unlock }: AchievementCardProps) {
  const picture = useRef<HTMLSpanElement>(null)
  const [done, setDone] = useState(false)
  const changing = unlock && !done ? unlock : undefined
  const playing = useInView(picture, changing !== undefined) && changing !== undefined
  usePlayback(playing, () => setDone(true), UNLOCK_MS + (unlock?.delayMs ?? 0))

  return (
    <article className="vedute-achievement-card" data-unlocked={unlocked ? '' : undefined}
      data-unlocking={changing && (playing ? 'playing' : 'waiting')}
      data-from-locked={changing?.fromLocked ? '' : undefined}
      style={changing && { '--delay': `${changing.delayMs}ms` } as CSSProperties}>
      {changing ? (
        <span ref={picture} className="vedute-achievement-badge vedute-achievement-change"
          data-gleam={badge.src ? '' : undefined}
          style={badge.src ? { '--badge': `url("${badge.src}")` } as CSSProperties : undefined}>
          <BadgePicture {...changing.from} />
          <BadgePicture {...badge} />
        </span>
      ) : <BadgePicture {...badge} />}
      <h3 className="type-body-strong wrap-break-word lg:type-h3">{title}</h3>
      <p className="type-note text-ochra">{reward}</p>
      <p className="type-note text-balance text-ink-soft">{description}</p>
      {levels && (
        <ul className="vedute-achievement-levels type-note text-ink-soft">
          {levels.map((level) => (
            <li key={level.label}>
              <BadgePicture {...level.badge} />
              {level.label}
              <span className="sr-only">{level.statusLabel}</span>
            </li>
          ))}
        </ul>
      )}
      <div className="type-note mt-auto pt-1 text-ink-soft">
        {unlocked ? (
          <p className="text-balance text-ochra">
            <CircleCheck className="mr-1 inline size-4 align-text-bottom" aria-hidden="true" />
            <span>{statusLabel}</span>
          </p>
        ) : <p>{statusLabel}</p>}
        {progress && <p className="text-balance">{progress}</p>}
      </div>
    </article>
  )
}

export function AchievementCardSkeleton() {
  return (
    <div className="vedute-achievement-card" data-skeleton="">
      <Skeleton className="vedute-achievement-badge" />
      <Skeleton className="h-6 w-24 max-w-full" />
      <Skeleton className="h-5 w-16" />
      <Skeleton className="h-5 w-32 max-w-full" />
      <Skeleton className="mt-auto h-5 w-20" />
    </div>
  )
}
