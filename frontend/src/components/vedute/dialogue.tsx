import type { ReactElement, ReactNode } from 'react'
import { Slot } from 'radix-ui'
import { cn } from 'cn'

export function DialogueBubble({ speaker, label, currentLabel, guide, children }: {
  speaker: 'socrates' | 'student'
  label: string
  currentLabel?: string
  /** 首次使用指引要亮出這則時的目標名稱。 */
  guide?: string
  children: ReactNode
}) {
  const student = speaker === 'student'
  return (
    <div className={cn('vedute-dialogue-bubble flex w-fit min-w-0 flex-col gap-1 text-left',
      student ? 'items-end self-end' : 'items-start self-start',
    )} data-speaker={speaker} data-guide={guide} data-current={currentLabel ? '' : undefined}>
      <div className={cn('type-note flex flex-wrap items-baseline gap-x-2', student ? 'justify-end text-ink-soft' : 'text-caeruleum')}>
        {student && <span className="font-greek" aria-hidden="true">ΜΑΘΗΤΗΣ</span>}
        <span className={cn('min-w-0 wrap-anywhere', student && 'text-right')}>{label}</span>
        {!student && <span className="font-greek" aria-hidden="true">ΣΩΚΡΑΤΗΣ</span>}
        {currentLabel && <span className="text-chalk">{currentLabel}</span>}
      </div>
      <div className={cn('vedute-dialogue-text max-w-full px-4 py-2.5 wrap-anywhere text-ink', student ? 'type-body' : 'type-body-strong')}>{children}</div>
    </div>
  )
}

/** Applies the writing line without replacing the caller's textarea, events or ref. */
export function DialogueInput({ children }: { children: ReactElement }) {
  return <Slot.Root className="vedute-input vedute-dialogue-input">{children}</Slot.Root>
}
