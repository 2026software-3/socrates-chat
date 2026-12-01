import { useId } from 'react'
import { CircleCheck, Trophy } from 'lucide-react'
import { Button } from './button'
import { Skeleton } from './skeleton'
import './task-card.css'

type TaskCardProps = {
  title: string
  progress: string
  reward: string
  state: 'incomplete' | 'ready' | 'claimed'
  statusLabel: string
  actionLabel: string
  disabled: boolean
  onClaim: () => void
}

export function TaskCard({ title, progress, reward, state, statusLabel, actionLabel, disabled, onClaim }: TaskCardProps) {
  const titleId = useId()
  return (
    <article className="vedute-task-card" data-state={state}>
      <h3 id={titleId} className="type-body-strong wrap-break-word lg:type-h3">{title}</h3>
      <div className="type-note flex flex-wrap gap-x-2 text-ink-soft lg:flex-col-reverse">
        <p>{progress}</p>
        <p className="text-ochra">{reward}</p>
      </div>
      {state === 'claimed' ? (
        <p className="vedute-task-card-claimed type-note flex min-h-11 items-center justify-center gap-2 rounded-sm border border-aerugo px-2 text-aerugo">
          <CircleCheck className="size-4 shrink-0" aria-hidden="true" />
          {statusLabel}
        </p>
      ) : (
        <Button className="vedute-task-card-action" disabled={disabled || state === 'incomplete'}
          onClick={onClaim} aria-describedby={titleId}>
          {actionLabel}
          <Trophy aria-hidden="true" />
        </Button>
      )}
      {state === 'incomplete' && <span className="sr-only">{statusLabel}</span>}
    </article>
  )
}

export function TaskCardSkeleton() {
  return (
    <div className="vedute-task-card" data-skeleton="">
      <Skeleton className="h-6 w-3/4" />
      <Skeleton className="h-5 w-1/2" />
      <Skeleton className="h-11 w-full md:w-28 lg:w-3/4" />
    </div>
  )
}

export function TaskProgress({ label, value, total }: { label: string; value: number; total: number }) {
  return <progress className="vedute-task-progress" aria-label={label} value={value} max={total} />
}
