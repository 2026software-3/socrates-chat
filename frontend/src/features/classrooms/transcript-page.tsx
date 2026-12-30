import { CircleCheck, Clock, FileText, Flag, ListChecks, LockKeyhole, MessageSquare, Network, type LucideIcon } from 'lucide-react'
import { Link, useParams } from 'react-router'
import { useAuth } from '@/auth/auth-context'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { DialogueBubble } from '@/components/vedute/dialogue'
import { InfoHint } from '@/components/vedute/info-hint'
import { Meta } from '@/components/vedute/meta'
import { useClassroomsBase } from '@/features/classrooms/use-base'
import { useFocusHeader } from '@/components/vedute/shell'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { errorText, useI18n, useT } from '@/i18n'
import { isApiError } from '@/lib/api'
import { formatDate } from '@/lib/format'
import type { Message, Transcript } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { cn } from '@/lib/utils'

type TeacherInsights = {
  conversation_id: string
  status: 'missing' | 'pending' | 'failed' | 'ready'
  stance: string | null
  claim: string | null
  reasons: string | null
}

function SummaryField({ icon: Icon, label, text }: { icon: LucideIcon; label: string; text: string }) {
  return (
    <div className="flex items-start gap-3">
      <span className="flex size-8 shrink-0 items-center justify-center bg-paper-deep text-ink" aria-hidden="true">
        <Icon size={18} strokeWidth={1.5} />
      </span>
      <div className="min-w-0 space-y-1">
        <h3 className="type-body-strong text-ink">{label}</h3>
        <p className="type-body whitespace-pre-wrap text-ink">{text}</p>
      </div>
    </div>
  )
}

/** 摘要獨立讀取，失敗或重試時仍可閱讀原文。 */
function TranscriptInsights({ conversationId }: { conversationId: string }) {
  const t = useT()
  const { data, error, loading, reload } = useFetch<TeacherInsights>(
    `/api/summaries/${encodeURIComponent(conversationId)}/insights`,
  )
  const ready = data?.status === 'ready'
  const claim = ready ? data.claim?.trim() : null

  return (
    <div className="space-y-4">
      <section aria-labelledby="insights-heading" className="space-y-4 border border-ink bg-surface p-3 sm:p-4">
        <div className="flex items-center gap-2">
          <h2 id="insights-heading" className="type-h2 text-ink">{t('teacher.transcript.summary')}</h2>
          {ready && <InfoHint label={t('common.hint.about', { topic: t('teacher.transcript.summary') })}>{t('teacher.transcript.notice')}</InfoHint>}
        </div>
        {loading ? (
          <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-3">
            <Skeleton className="h-6 w-2/5" />
            <Skeleton className="h-12 w-full" />
          </SkeletonRegion>
        ) : error ? (
          <Alert kind="error">
            <p>{errorText(t, error)}</p>
            {error.requestId ? <p>{t('common.requestId', { id: error.requestId })}</p> : null}
            <Button variant="quiet" className="mt-2 focus-visible:outline-solid" onClick={reload}>
              {t('common.retry')}
            </Button>
          </Alert>
        ) : ready ? (
          <>
            {data.stance?.trim() && <SummaryField icon={FileText} label={t('teacher.summaries.stance')} text={data.stance} />}
            {claim && <SummaryField icon={Flag} label={t('teacher.transcript.claim')} text={claim} />}
          </>
        ) : (
          <p role="status" className="type-body text-ink-soft">
            {data?.status === 'pending' ? t('chat.summary.pending')
              : data?.status === 'failed' ? t('chat.summary.failed') : t('teacher.transcript.missing')}
          </p>
        )}
      </section>
      {!loading && !error && ready && data.reasons?.trim() ? (
        <section aria-labelledby="reasoning-heading" className="space-y-4 border border-ink bg-surface p-3 sm:p-4">
          <h2 id="reasoning-heading" className="type-h2 text-ink">{t('teacher.transcript.reasoning')}</h2>
          <SummaryField icon={ListChecks} label={t('teacher.summaries.reasons')} text={data.reasons} />
        </section>
      ) : null}
    </div>
  )
}

function Entry({ message, studentName }: { message: Message; studentName: string }) {
  const t = useT()
  const fromStudent = message.role === 'student'
  return (
    <li className={cn('flex min-w-0 flex-col', fromStudent ? 'items-end' : 'items-stretch')}>
      <DialogueBubble
        speaker={fromStudent ? 'student' : 'socrates'}
        label={fromStudent ? studentName : t('teacher.transcript.ai')}
      >
        <p className="whitespace-pre-wrap">{message.content}</p>
      </DialogueBubble>
    </li>
  )
}

/** 教師（或管理者，內容為 `message`）唯讀檢視一場已結束的活動對話（S-02.1）。沒有輸入框，也不能送出任何東西。 */
export function TranscriptPage() {
  const t = useT()
  const { lang } = useI18n()
  const base = useClassroomsBase()
  const auth = useAuth()
  const { classroomId, conversationId } = useParams()
  const transcript = useFetch<Transcript>(`/api/summaries/${encodeURIComponent(conversationId ?? '')}/messages?language=${lang}`)
  const data = transcript.data
  // Figma E23：返回列標題寫「對話原文」，學生與活動名稱放在內容最上方
  useFocusHeader(t('teacher.transcript.list'))
  if (transcript.error) {
    const error = transcript.error
    return (
      <Alert kind="error" className="wrap-anywhere">
        <p>{errorText(t, error)}</p>
        {isApiError(error) && error.requestId ? <p>{t('common.requestId', { id: error.requestId })}</p> : null}
        <Button variant="quiet" className="mt-2 focus-visible:outline-solid" onClick={transcript.reload}>
          {t('common.retry')}
        </Button>
      </Alert>
    )
  }
  if (!data) {
    return (
      <SkeletonRegion loadingLabel={t('common.loading')} className="mx-auto w-full max-w-5xl space-y-4">
        <Skeleton className="h-8 w-2/5" />
        <Skeleton className="h-11 w-full" />
        <Skeleton className="h-16 w-4/5" />
        <Skeleton className="ml-auto h-16 w-3/5" />
      </SkeletonRegion>
    )
  }

  const studentName = data.student_name ?? t('teacher.summaries.unnamed')
  return (
    <div className="mx-auto w-full min-w-0 max-w-3xl wrap-anywhere">
      <section className="space-y-6">
        <header className="space-y-1">
          <h1 className="type-h2 text-ink">
            {/* 學生名稱連回同一間教室的學生頁（原本的麵包屑只留這一個必要連結） */}
            <Link
              to={`${base}/${classroomId ?? data.classroom_id}/students/${data.student_user_id}`}
              className="vedute-title-link"
            >
              {studentName}
            </Link>
            <span aria-hidden="true" className="mx-2 text-ink-faint">｜</span>{data.title}{' '}
            <InfoHint icon={LockKeyhole} label={t('teacher.transcript.readOnlyLabel')} className="text-ink-soft">{t('teacher.transcript.readOnly')}</InfoHint>
          </h1>
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
            <Meta variant="bibliographic" icon={CircleCheck} value={t('teacher.transcript.endedActivity')} />
            <Meta variant="bibliographic" icon={MessageSquare} value={t('chat.round', { count: data.turn_count })} />
            <Meta variant="bibliographic" icon={Clock} value={t('teacher.transcript.endedAt', { date: formatDate(data.ended_at, lang) })} />
          </div>
          {auth.status === 'authed' && auth.me.roles.teacher && !auth.me.roles.admin && (
            <Button asChild variant="quiet">
              <Link to="argument-tree"><Network aria-hidden />{t('chat.tree.button')}</Link>
            </Button>
          )}
        </header>
        <section aria-labelledby="transcript-heading" className="space-y-4 border border-ink bg-surface p-3 sm:p-4">
          <h2 id="transcript-heading" className="type-h2 text-ink">{t('teacher.transcript.list')}</h2>
          {data.messages.length > 0 ? (
            <ol aria-label={t('teacher.transcript.list')} className="space-y-4">
              {data.messages.map((message) => (
                <Entry key={message.id} message={message} studentName={studentName} />
              ))}
            </ol>
          ) : (
            <p className="type-note border border-dashed border-ink-faint p-4 text-center text-ink-soft">
              {t('teacher.transcript.empty')}
            </p>
          )}
        </section>
        <TranscriptInsights key={data.conversation_id} conversationId={data.conversation_id} />
      </section>
    </div>
  )
}
