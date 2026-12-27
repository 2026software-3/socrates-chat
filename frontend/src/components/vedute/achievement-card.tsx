import { CircleCheck, Trophy } from 'lucide-react'
import { Skeleton } from './skeleton'
import './achievement-card.css'

type Badge = { src?: string }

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
}

/** An achievement without artwork (added by an administrator) shows a trophy. */
function BadgePicture({ src }: Badge) {
  return src
    ? <img src={src} alt="" className="vedute-achievement-badge" />
    : <span className="vedute-achievement-badge" data-fallback="" aria-hidden="true"><Trophy /></span>
}

export function AchievementCard({ badge, title, description, reward, unlocked, statusLabel, progress, levels }: AchievementCardProps) {
  return (
    <article className="vedute-achievement-card" data-unlocked={unlocked ? '' : undefined}>
      <BadgePicture {...badge} />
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
