import { useEffect, useId } from 'react'
import {
  Calendar,
  Eye,
  Lightbulb,
  MessageSquare,
  RotateCw,
  School,
  ShieldCheck,
  Sparkles,
  type LucideIcon,
} from 'lucide-react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Meta } from '@/components/vedute/meta'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { useSummary } from '@/features/chat/use-summary'
import { ResponsiveStageScale } from '@/features/chat/stage-indicator'
import { errorText, useI18n, useT } from '@/i18n'
import { isApiError } from '@/lib/api'
import { formatDate } from '@/lib/format'

type Props = {
  conversationId: string
  topicTitle?: string
  turnCount?: number
  classroomName?: string | null
  classroomActivity?: boolean
  stage?: 1 | 2 | 3
  endedAt?: string | null
  onRetryDetail?: () => void
  pollMs?: number
  maxPollMs?: number
  onReadyChange?: (ready: boolean) => void
}

export function SummaryPanel({
  conversationId,
  topicTitle,
  turnCount,
  classroomName,
  classroomActivity,
  stage,
  endedAt,
  onRetryDetail,
  pollMs,
  maxPollMs,
  onReadyChange,
}: Props) {
  const t = useT()
  const { lang } = useI18n()
  const titleId = useId()
  const { state, check, retry, retrying, retryError } = useSummary(conversationId, { pollMs, maxPollMs })

  const ready = state.kind === 'ready'
  useEffect(() => {
    onReadyChange?.(ready)
  }, [ready, onReadyChange])

  const completed = state.kind === 'ready' ? formatDate(state.summary.completed_at, lang) : ''
  const ended = formatDate(endedAt ?? null, lang)
  const translation = state.kind === 'ready' && state.summary.translation?.language === lang ? state.summary.translation : null
  const claim = state.kind === 'ready' ? state.summary.claim?.trim() : null
  const stance = state.kind === 'ready' ? translation?.stance?.trim() || state.summary.stance?.trim() : null
  const reasons = state.kind === 'ready' ? translation?.reasons?.trim() || state.summary.reasons?.trim() : null

  return (
    <section
      role="region"
      aria-labelledby={titleId}
      className="min-w-0 space-y-5 rounded-none border border-ink bg-surface p-4 md:p-6 lg:flex-1"
    >
      <header className="space-y-4">
        <div className="flex items-start gap-3.5 md:gap-4">
          <div className="min-w-0 flex-1 space-y-1">
            <p className="type-note text-ink-soft">{t('chat.summary.ended')}</p>
            <h2 id={titleId} className="type-h2 text-ink">
              {t('chat.summary.title')}
            </h2>
            {topicTitle ? (
              <p className="type-body-strong wrap-break-word text-ink">{topicTitle}</p>
            ) : null}
            {classroomName || classroomActivity || typeof turnCount === 'number' || ended || completed ? (
              <div className="flex flex-wrap items-center gap-x-4 gap-y-1 pt-0.5">
                {classroomName ? <Meta icon={School} variant="bibliographic" value={classroomName} /> : null}
                {typeof turnCount === 'number' ? (
                  <Meta icon={MessageSquare} variant="bibliographic" value={t('chat.round', { count: turnCount })} />
                ) : null}
                {ended && endedAt ? (
                  <Meta icon={Calendar} variant="bibliographic" value={
                    <time dateTime={endedAt}>{t('chat.summary.endedAt', { date: ended })}</time>
                  } />
                ) : null}
                {classroomActivity ? (
                  <Meta icon={Eye} variant="bibliographic" value={t('chat.summary.teacherVisibility')} />
                ) : null}
                {completed && !ended ? (
                  <Meta icon={Calendar} variant="bibliographic" value={t('chat.summary.completedAt', { date: completed })} />
                ) : null}
              </div>
            ) : null}
          </div>
        </div>
        {onRetryDetail ? (
          <Alert kind="error" className="space-y-2">
            <p>{t('chat.summary.detailError')}</p>
            <Button variant="quiet" onClick={onRetryDetail}>{t('common.retry')}</Button>
          </Alert>
        ) : null}
        {stage ? <ResponsiveStageScale stage={stage} /> : null}
        <div aria-hidden="true" className="space-y-0.5">
          <div className="border-b border-ink" />
          <div className="border-b border-ink" />
        </div>
      </header>

      <div aria-live="polite" className="space-y-5">
        {state.kind === 'pending' ? (
          <SkeletonRegion loadingLabel={t('chat.summary.pending')} className="space-y-4">
            <div className="space-y-2 border-l-[3px] border-ink-faint bg-paper px-4 py-3.5">
              <Skeleton className="h-4 w-24" />
              <Skeleton className="h-6 w-4/5" />
            </div>
            <div className="space-y-4">
              <div className="flex items-start gap-3">
                <Skeleton className="size-9 shrink-0 rounded-none" />
                <div className="min-w-0 flex-1 space-y-2">
                  <Skeleton className="h-4 w-20" />
                  <Skeleton className="h-5 w-3/4" />
                </div>
              </div>
              <div className="flex items-start gap-3">
                <Skeleton className="size-9 shrink-0 rounded-none" />
                <div className="min-w-0 flex-1 space-y-2">
                  <Skeleton className="h-4 w-24" />
                  <Skeleton className="h-5 w-5/6" />
                  <Skeleton className="h-5 w-3/5" />
                </div>
              </div>
            </div>
          </SkeletonRegion>
        ) : null}

        {state.kind === 'timeout' ? (
          <Alert kind="info" className="space-y-3">
            <p className="type-body-strong text-ink">{t('chat.summary.slow')}</p>
            <Button variant="quiet" onClick={check}>
              <RotateCw aria-hidden="true" strokeWidth={1.5} />
              {t('chat.summary.check')}
            </Button>
          </Alert>
        ) : null}

        {state.kind === 'error' ? (
          <Alert kind="error" className="space-y-3">
            <p className="type-body-strong">{errorText(t, state.error)}</p>
            {isApiError(state.error) && state.error.requestId ? (
              <p className="type-note">{t('common.requestId', { id: state.error.requestId })}</p>
            ) : null}
            <Button variant="quiet" onClick={check}>
              <RotateCw aria-hidden="true" strokeWidth={1.5} />
              {t('common.retry')}
            </Button>
          </Alert>
        ) : null}

        {state.kind === 'failed' ? (
          <Alert kind="error" className="space-y-3">
            <p className="type-body-strong">{t('chat.summary.failed')}</p>
            {retryError ? <p className="type-note">{errorText(t, retryError)}</p> : null}
            <Button variant="quiet" disabled={retrying} onClick={retry}>
              <RotateCw aria-hidden="true" strokeWidth={1.5} />
              {t('chat.summary.retry')}
            </Button>
          </Alert>
        ) : null}

        {state.kind === 'ready' ? (
          <>
            {!claim && !stance && !reasons ? (
              <p className="type-body text-ink-soft">{t('chat.summary.empty')}</p>
            ) : null}
            {claim ? (
              <div data-vedute-claim="" className="border-l-[3px] border-ink bg-paper px-4 py-3.5">
                <p className="type-note text-ink-soft">{t('chat.summary.claim')}</p>
                <p className="type-h3 mt-1 wrap-break-word text-ink">{claim}</p>
              </div>
            ) : null}

            {stance || reasons ? (
              <div className="space-y-4">
                <SummaryIconRow
                  icon={ShieldCheck}
                  label={t('chat.summary.stance')}
                  text={stance}
                />
                <SummaryIconRow
                  icon={Lightbulb}
                  label={t('chat.summary.reasons')}
                  text={reasons}
                />
              </div>
            ) : null}

            {state.summary.translation_pending ? (
              <Alert kind="info">
                <p>{t('chat.summary.translationPending')}</p>
              </Alert>
            ) : null}

            <div data-vedute-ai-note="" className="flex items-start gap-2.5 border-t border-ink-faint pt-3.5">
              <Sparkles aria-hidden="true" className="mt-1 size-4 shrink-0 text-caeruleum" strokeWidth={1.5} />
              <p className="type-note text-caeruleum">
                <span>{t('chat.summary.note')}</span>{' '}
                <span className="text-ink-soft">{t('chat.summary.stanceContextNote')}</span>
              </p>
            </div>

          </>
        ) : null}
      </div>
    </section>
  )
}

function SummaryIconRow({ icon: Icon, label, text }: { icon: LucideIcon; label: string; text: string | null | undefined }) {
  if (!text) return null
  return (
    <div className="flex items-start gap-3">
      <span
        data-vedute-icon-box=""
        aria-hidden="true"
        className="flex size-9 shrink-0 items-center justify-center border border-ink-faint bg-paper text-ink"
      >
        <Icon size={18} strokeWidth={1.5} />
      </span>
      <div className="min-w-0 flex-1">
        <h3 className="type-body-strong text-ink">{label}</h3>
        <p className="type-body mt-0.5 whitespace-pre-wrap wrap-break-word text-ink">{text}</p>
      </div>
    </div>
  )
}
