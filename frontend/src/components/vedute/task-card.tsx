import { useId, type CSSProperties } from 'react'
import { CircleCheck, Trophy } from 'lucide-react'
import { Button } from './button'
import { Skeleton } from './skeleton'
import './task-card.css'

type TaskCardProps = {
  row?: boolean
  /** Decorative picture of the task; the title already names it. */
  icon?: string
  title: string
  progress: string
  reward: string
  state: 'incomplete' | 'ready' | 'claimed'
  statusLabel: string
  actionLabel: string
  disabled: boolean
  /** Plays the stamp on a card whose reward was just claimed. */
  stamped?: boolean
  /** Place of the card in the ring that runs through its group; leave out when none plays. */
  celebrateStep?: number
  onClaim: (button: HTMLButtonElement) => void
}

export function TaskCard({ row = false, icon, title, progress, reward, state, statusLabel, actionLabel, disabled, stamped = false, celebrateStep, onClaim }: TaskCardProps) {
  const titleId = useId()
  return (
    <article className="vedute-task-card" data-state={state} data-row={row || undefined} data-icon={icon ? '' : undefined}
      data-stamped={stamped && state === 'claimed' ? '' : undefined}
      data-celebrate={celebrateStep === undefined ? undefined : ''}
      style={celebrateStep === undefined ? undefined : { '--step': celebrateStep } as CSSProperties}>
      {icon && <img src={icon} alt="" className="vedute-task-card-icon" />}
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
          onClick={(event) => onClaim(event.currentTarget)} aria-describedby={titleId}>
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
    <div className="vedute-task-card" data-skeleton="" data-icon="">
      <Skeleton className="vedute-task-card-icon" />
      <Skeleton className="h-6 w-24 max-w-full" />
      <div><Skeleton className="h-5 w-32" /></div>
      <div data-skeleton-action=""><Skeleton className="h-11 w-28" /></div>
    </div>
  )
}

export function TaskProgress({ label, value, total }: { label: string; value: number; total: number }) {
  return <progress className="vedute-task-progress" aria-label={label} value={value} max={total} />
}
