import { ExplorationChart } from './exploration-chart'
import { useId, type ReactNode, type Ref } from 'react'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/vedute/button'
import { Skeleton } from '@/components/vedute/skeleton'
import { ErrorBlock } from '@/components/page'
import { InfoHint } from '@/components/vedute/info-hint'
import { RadarResult } from '@/features/chat/radar-chart'
import { useRadar } from '@/features/chat/use-radar'
import { errorText, useT } from '@/i18n'

type Props = { conversationId: string; pollMs?: number; maxPollMs?: number; detailsRef?: Ref<HTMLElement> }

export function RadarPanel({ conversationId, pollMs, maxPollMs, detailsRef }: Props) {
  const t = useT()
  const titleId = useId()
  const { state, check, start, starting, startError } = useRadar(conversationId, { pollMs, maxPollMs })
  const radar = state.kind === 'loaded' ? state.radar : null
  if (radar?.exploration) return <ExplorationChart view={radar.exploration} />

  if ((state.kind === 'loading' && state.initial) || radar?.status === 'summary_not_ready') return null

  const startButton = (label: string) => (
    <Button variant="quiet" className="mt-2 whitespace-normal" disabled={starting} onClick={() => void start()}>
      {label}
    </Button>
  )
  const startFailure = startError ? <AlertDescription>{errorText(t, startError)}</AlertDescription> : null
  const computing = state.kind === 'loading' || (radar?.status === 'pending' && !radar.retryable)

  let body: ReactNode = null
  if (computing) {
    body = (
      <div role="status" className="space-y-2">
        <p className="text-muted-foreground text-sm">{t('chat.radar.pending')}</p>
        <Skeleton className="h-4 w-1/2" />
      </div>
    )
  } else if (state.kind === 'timeout') {
    body = (
      <Alert role="status">
        <AlertTitle>{t('chat.radar.slow')}</AlertTitle>
        <Button variant="quiet" className="mt-2" onClick={check}>
          {t('chat.radar.check')}
        </Button>
      </Alert>
    )
  } else if (state.kind === 'error') {
    body = <ErrorBlock error={state.error} onRetry={check} />
  } else if (radar?.status === 'failed') {
    body = (
      <Alert variant="destructive" role="alert">
        <AlertTitle>{t('chat.radar.failed')}</AlertTitle>
        {startFailure}
        {radar.retryable ? startButton(t('chat.radar.retry')) : null}
      </Alert>
    )
  } else if (radar?.status === 'pending') {
    body = (
      <Alert role="status">
        <AlertTitle>{t('chat.radar.stuck')}</AlertTitle>
        {startFailure}
        {startButton(t('chat.radar.retry'))}
      </Alert>
    )
  } else if (radar?.status === 'not_started') {
    body = (
      <Alert role="status">
        <AlertTitle>{t('chat.radar.notStarted')}</AlertTitle>
        {startFailure}
        {radar.retryable ? startButton(t('chat.radar.start')) : null}
      </Alert>
    )
  } else if (radar?.status === 'dimensions_pending') {
    body = (
      <Alert role="status">
        <AlertTitle>{t('chat.radar.dimensionsPending')}</AlertTitle>
        <Button variant="quiet" className="mt-2" onClick={check}>
          {t('chat.radar.check')}
        </Button>
      </Alert>
    )
  } else if (radar?.status === 'unavailable') {
    body = <p className="text-muted-foreground text-sm">{t('chat.radar.unavailable')}</p>
  } else if (radar?.status === 'ready') {
    body = <RadarResult radar={radar} detailsRef={detailsRef} />
  }

  return (
    <section aria-labelledby={titleId} className="min-w-0 space-y-3 border border-ink-faint bg-surface p-4">
      <div className="flex items-center gap-2">
        <h2 id={titleId} className="type-h2 text-ink">{t('chat.radar.title')}</h2>
        {radar?.status === 'ready' ? (
          <InfoHint label={t('common.hint.about', { topic: t('chat.radar.title') })}>
            {t(radar.scale === 'stance' ? 'chat.stance.note' : 'chat.radar.note')}
          </InfoHint>
        ) : null}
      </div>
      <div aria-live="polite" className="space-y-3">
        {body}
      </div>
    </section>
  )
}
