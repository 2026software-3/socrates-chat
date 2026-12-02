import { CircleCheck, Clock, LockKeyhole } from 'lucide-react'
import { Link, useParams } from 'react-router'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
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

/** Figma E23：每則訊息上方一行「序號／發話者・來源」，AI 滿寬龐貝藍薄染＋左線，學生靠右、右側墨線。 */
function Entry({ message, index, studentName }: { message: Message; index: number; studentName: string }) {
  const t = useT()
  const fromStudent = message.role === 'student'
  const source = t(message.source === 'text' ? 'teacher.transcript.text' : 'teacher.transcript.voice')
  return (
    <li className={cn('flex min-w-0 flex-col gap-1', fromStudent ? 'items-end' : 'items-stretch')}>
      <p className="type-note text-ink-soft">
        {index} ／ {fromStudent ? studentName : t('teacher.transcript.aiTurn')}・{source}
      </p>
      <div className={cn(
        'min-w-0 space-y-1 px-4 py-3 wrap-anywhere',
        fromStudent ? 'max-w-5/6 border-r border-ink text-right' : 'border-l-3 border-caeruleum bg-caeruleum-wash/50',
      )}>
        <p className={cn('type-note flex flex-wrap items-baseline gap-x-2', fromStudent ? 'justify-end text-ink-soft' : 'text-caeruleum')}>
          {fromStudent ? <span aria-hidden="true" className="type-latin-small">DISC.</span> : null}
          <span className="min-w-0">{fromStudent ? studentName : t('teacher.transcript.ai')}</span>
          {fromStudent ? null : <span aria-hidden="true" className="type-latin-small">INTER.</span>}
        </p>
        <p className={cn('whitespace-pre-wrap text-ink', fromStudent ? 'type-body' : 'type-body-strong')}>{message.content}</p>
      </div>
    </li>
  )
}

/** 教師（或管理者，內容為 `message`）唯讀檢視一場已結束的活動對話（S-02.1）。沒有輸入框，也不能送出任何東西。 */
export function TranscriptPage() {
  const t = useT()
  const { lang } = useI18n()
  const base = useClassroomsBase()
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
              className="inline-flex min-h-11 items-center underline decoration-chalk decoration-1 underline-offset-4 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-chalk"
            >
              {studentName}
            </Link>
            <span aria-hidden="true" className="mx-2 text-ink-faint">｜</span>{data.title}
          </h1>
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
            <Meta variant="bibliographic" icon={CircleCheck} value={t('teacher.transcript.endedActivity')} />
            <Meta variant="bibliographic" icon={Clock} value={t('teacher.transcript.endedAt', { date: formatDate(data.ended_at, lang) })} />
          </div>
        </header>
        <div role="status" className="type-note flex items-start gap-2 border border-ink-faint bg-paper px-3 py-2 text-ink">
          <LockKeyhole className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <p>{t('teacher.transcript.readOnly')}</p>
        </div>
        <section aria-labelledby="transcript-heading" className="space-y-4 border border-ink bg-surface p-3 sm:p-4">
          <div className="space-y-1">
            <h2 id="transcript-heading" className="type-h2 text-ink">{t('teacher.transcript.list')}</h2>
            {data.messages.length > 0 ? (
              <p className="type-body text-ink-soft">{t('teacher.transcript.intro', { count: data.messages.length })}</p>
            ) : null}
          </div>
          {data.messages.length > 0 ? (
            <ol aria-label={t('teacher.transcript.list')} className="space-y-4">
              {data.messages.map((message, index) => (
                <Entry key={message.id} message={message} index={index + 1} studentName={studentName} />
              ))}
            </ol>
          ) : (
            <p className="type-note border border-dashed border-ink-faint p-4 text-center text-ink-soft">
              {t('teacher.transcript.empty')}
            </p>
          )}
        </section>
      </section>
    </div>
  )
}
