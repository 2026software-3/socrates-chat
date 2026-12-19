import { Fragment } from 'react'
import { StageScale } from '@/components/vedute/stage-scale'
import { useT } from '@/i18n'
import { cn } from '@/lib/utils'

const STAGES = [1, 2, 3] as const

export function StageIndicator({ stage }: { stage: 1 | 2 | 3 }) {
  const t = useT()
  return (
    <ol aria-label={t('chat.stage.label')} className="flex flex-wrap items-center gap-2" data-testid="stage-indicator">
      {STAGES.map((step, i) => (
        <Fragment key={step}>
          {i > 0 ? <li aria-hidden className="text-muted-foreground list-none">→</li> : null}
          <li
            aria-current={step === stage ? 'step' : undefined}
            className={cn(
              'rounded-full border px-2.5 py-1 text-xs',
              step === stage ? 'border-foreground bg-foreground text-background' : 'text-muted-foreground',
            )}
          >
            {t(`chat.stage.${step}`)}
          </li>
        </Fragment>
      ))}
    </ol>
  )
}

export function ResponsiveStageScale({ stage }: { stage: 1 | 2 | 3 }) {
  const t = useT()
  const labels = [t('chat.stage.1'), t('chat.stage.2'), t('chat.stage.3')] as const
  const ariaLabel = t('chat.stage.label')
  return (
    <>
      <div className="flex lg:hidden">
        <StageScale variant="compact" stage={stage} labels={labels} ariaLabel={ariaLabel} />
      </div>
      <div className="hidden lg:flex" data-testid="stage-indicator">
        <StageScale stage={stage} labels={labels} ariaLabel={ariaLabel} />
      </div>
    </>
  )
}
