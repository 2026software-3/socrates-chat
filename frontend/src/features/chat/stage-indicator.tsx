import { Fragment } from 'react'
import { cn } from '@/lib/utils'
import { useT } from '@/i18n'

const STAGES = [1, 2, 3] as const

export function StageIndicator({ stage }: { stage: 1 | 2 | 3 }) {
  const t = useT()
  return (
    <ol aria-label={t('chat.stage.label')} className="flex flex-wrap items-center gap-2" data-testid="stage-indicator">
      {STAGES.map((s, i) => (
        <Fragment key={s}>
          {i > 0 ? (
            <li aria-hidden className="text-muted-foreground list-none">
              →
            </li>
          ) : null}
          <li
            aria-current={s === stage ? 'step' : undefined}
            className={cn(
              'rounded-full border px-2.5 py-1 text-xs',
              s === stage ? 'border-foreground bg-foreground text-background' : 'text-muted-foreground',
            )}
          >
            {t(`chat.stage.${s}`)}
          </li>
        </Fragment>
      ))}
    </ol>
  )
}
