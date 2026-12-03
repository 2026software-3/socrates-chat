import { ArrowRight, Lock, Play } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Link, useMatch, useNavigate, useParams, useSearchParams } from 'react-router'
import { EmptyBlock, ErrorBlock, LoadingBlock } from '@/components/page'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { Button as VeduteButton } from '@/components/vedute/button'
import { InfoHint } from '@/components/vedute/info-hint'
import { errorText, useI18n, useT } from '@/i18n'
import type { Available } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { useTopicStart } from './use-topic-start'
import { studentActivityStatus } from './activity-availability'

const MAX_TIMEOUT_MS = 2_147_483_647

/**
 * 學生的題目詳情頁：開始討論前先看題目與引導問題（S-04.8）。
 * 引導問題只是給學生想清楚用，沒有引導問題就不顯示該區塊。
 * 從活動的題目進來時帶 `?activity=<id>`，開始討論就算在該活動底下。
 */
export function TopicDetailPage() {
  const t = useT()
  const { lang } = useI18n()
  const navigate = useNavigate()
  const { topicId = '' } = useParams()
  const [search] = useSearchParams()
  const fromPractice = useMatch('/practice/:topicId') !== null
  const fromClassroom = !fromPractice && search.get('from') === 'classroom'
  const activityId = fromPractice ? null : search.get('activity')
  const query = search.get('q')
  const { data, error, loading, reload } = useFetch<Available>(`/api/catalog?language=${lang}`)
  const [now, setNow] = useState(Date.now)
  const { startingId, error: startError, start } = useTopicStart(fromClassroom ? () => setNow(Date.now()) : undefined)
  const starting = startingId !== undefined
  const activity = activityId ? data?.activities.find((item) => item.id === activityId) : undefined
  // 與活動目錄相同，只使用這個活動底下這一題的既有對話。
  const progress = activity?.topics.find((p) => p.topic_id === topicId)
  const activityStatus = activity ? studentActivityStatus(activity, now) : undefined
  const transitionAt = fromClassroom && progress
    ? activityStatus === 'upcoming' ? activity?.opens_at : activityStatus === 'open' ? activity?.closes_at : null
    : null

  useEffect(() => {
    if (!transitionAt) return
    const boundary = Date.parse(transitionAt)
    if (!Number.isFinite(boundary)) return
    const refreshClock = () => setNow(Date.now())
    // 以實際排程時的時間計算，涵蓋 Catalog 已載入但頁面時間尚未更新的情況。
    const remaining = boundary - Math.max(now, Date.now())
    const timer = window.setTimeout(refreshClock, Math.min(Math.max(0, remaining), MAX_TIMEOUT_MS))
    window.addEventListener('focus', refreshClock)
    document.addEventListener('visibilitychange', refreshClock)
    return () => {
      window.clearTimeout(timer)
      window.removeEventListener('focus', refreshClock)
      document.removeEventListener('visibilitychange', refreshClock)
    }
  }, [transitionAt, now])

  if (!data) return loading ? <LoadingBlock /> : <ErrorBlock error={error} onRetry={reload} />

  const topic = data.topics.find((x) => x.id === topicId)
  const classroomReturn = fromClassroom && activity?.classroom_id
  const back = fromPractice ? (
    <VeduteButton asChild variant="quiet" className="self-start">
      <Link to={query ? `/practice?${new URLSearchParams({ q: query })}` : '/practice'}>
        {t('student.practice.back')}
      </Link>
    </VeduteButton>
  ) : classroomReturn ? (
    <VeduteButton asChild variant="quiet" className="self-start">
      <Link to={`/classrooms/${encodeURIComponent(classroomReturn)}/activities`}>
        {t('student.classrooms.backToActivities')}
      </Link>
    </VeduteButton>
  ) : (
    <Link to="/" className="text-muted-foreground text-sm underline">
      {t('student.detail.back')}
    </Link>
  )
  if (!topic) {
    return (
      <div className="flex flex-col gap-4">
        {back}
        <EmptyBlock>{t('student.detail.notFound')}</EmptyBlock>
      </div>
    )
  }
  const questions = topic.guiding_questions ?? []
  const existing =
    progress?.conversation_id
      ? {
          conversation_id: progress.conversation_id,
          ended: progress.conversation_status === 'ended',
        }
      : undefined

  return (
    <div className="flex max-w-2xl flex-col gap-6">
      {back}
      <div className="flex flex-col gap-1">
        <h1 className="text-2xl leading-8 font-medium break-words">
          {topic.title}
          {topic.title_pending && <> <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint></>}
        </h1>
      </div>
      {questions.length > 0 ? (
        <section aria-labelledby="topic-guiding-heading" className="flex flex-col gap-3">
          <h2 id="topic-guiding-heading" className="text-lg leading-7 font-medium">
            {t('student.detail.guiding')}
          </h2>
          <ol className="flex list-decimal flex-col gap-2 pl-5">
            {questions.map((q, i) => (
              <li key={i} className="break-words whitespace-pre-line">
                {q}
                {topic.pending_questions?.includes(i) && <> <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint></>}
              </li>
            ))}
          </ol>
        </section>
      ) : null}
      {startError ? (
        <Alert variant="destructive" role="alert">
          <AlertTitle>{errorText(t, startError)}</AlertTitle>
        </Alert>
      ) : null}
      {fromClassroom && progress && !existing ? (
        <VeduteAlert className={activityStatus === 'ended' ? 'border-ink-faint bg-paper p-3' : 'sr-only'}>
          {activityStatus === 'ended' && (
            <span className="flex items-center gap-2"><Lock aria-hidden className="size-4 shrink-0" />{t('student.activities.deadlinePassed')}</span>
          )}
        </VeduteAlert>
      ) : null}
      <div>
        {fromClassroom && (!progress || activityStatus === 'upcoming' || activityStatus === 'hidden') ? (
          <VeduteButton variant="quiet" disabled>
            <Lock aria-hidden />{t(activityStatus === 'upcoming' ? 'student.activities.upcoming' : 'student.classrooms.unavailable')}
          </VeduteButton>
        ) : existing ? (
          // 每題在一個活動裡只有一場對話：已開始過就只能繼續或查看總結，不能再開始（後端會回 409）
          <VeduteButton
            variant={existing.ended ? 'quiet' : 'primary'}
            onClick={() => navigate(`/conversations/${existing.conversation_id}`)}
            aria-label={t(
              existing.ended ? 'student.available.viewSummaryNamed' : 'student.available.continueNamed',
              { title: topic.title },
            )}
          >
            {t(existing.ended ? 'chat.list.viewSummary' : 'student.available.continue')} <ArrowRight aria-hidden />
          </VeduteButton>
        ) : fromClassroom && activityStatus === 'ended' ? (
          <VeduteButton variant="quiet" disabled>{t('student.activities.ended')}</VeduteButton>
        ) : fromPractice ? (
          <VeduteButton onClick={() => void start(topicId)} disabled={starting}>
            {t(starting ? 'student.available.starting' : 'student.available.startPractice')}
          </VeduteButton>
        ) : (
          <VeduteButton onClick={() => {
            if (fromClassroom) {
              const currentTime = Date.now()
              if (!activity || studentActivityStatus(activity, currentTime) !== 'open') {
                setNow(currentTime)
                return
              }
            }
            void start(topicId, activityId)
          }} disabled={starting}>
            {starting ? t('student.available.starting') : t('student.available.start')} <Play aria-hidden />
          </VeduteButton>
        )}
      </div>
    </div>
  )
}
