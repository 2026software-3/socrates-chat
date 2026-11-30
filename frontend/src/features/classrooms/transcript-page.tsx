import { LockKeyhole } from 'lucide-react'
import { useParams } from 'react-router'
import { Page } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { useClassroomsBase } from '@/features/classrooms/use-base'
import { errorText, useI18n, useT } from '@/i18n'
import { isApiError } from '@/lib/api'
import { formatDate } from '@/lib/format'
import type { Message, Transcript } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { cn } from '@/lib/utils'

function Entry({ message, studentName }: { message: Message; studentName: string }) {
  const t = useT()
  const fromStudent = message.role === 'student'
  return (
    <li className={cn('flex min-w-0 flex-col', fromStudent ? 'items-end' : 'items-start')}>
      <div className={cn(
        'min-w-0 max-w-5/6 space-y-1 px-3 py-2 wrap-anywhere',
        fromStudent ? 'border-r border-ink text-right' : 'border-l-3 border-caeruleum bg-caeruleum-wash/50',
      )}>
        <div className={cn(
          'type-note flex flex-wrap items-baseline gap-x-2 gap-y-1',
          fromStudent ? 'justify-end text-ink-soft' : 'text-caeruleum',
        )}>
          <span className="min-w-0 font-bold">{fromStudent ? studentName : t('teacher.transcript.ai')}</span>
          {message.source !== 'text' ? <span>{t('teacher.transcript.voice')}</span> : null}
        </div>
        <p className="type-body whitespace-pre-wrap text-ink">{message.content}</p>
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
    <div className="mx-auto w-full min-w-0 max-w-5xl wrap-anywhere [&_nav_a]:inline-flex [&_nav_a]:min-h-11 [&_nav_a]:min-w-11 [&_nav_a]:items-center [&_nav_a:focus-visible]:outline-2 [&_nav_a:focus-visible]:outline-offset-2 [&_nav_a:focus-visible]:outline-chalk">
      <Page
        title={data.title}
        description={t('teacher.transcript.endedAt', { date: formatDate(data.ended_at, lang) })}
        crumbs={[
          { label: t('classrooms.nav'), to: base },
          { label: studentName, to: `${base}/${classroomId ?? data.classroom_id}/students/${data.student_user_id}` },
          { label: data.title },
        ]}
      >
        <div className="border border-ink-faint bg-paper p-2">
          <Alert>
            <div className="flex items-start gap-2">
              <LockKeyhole className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
              <p>{t('teacher.transcript.readOnly')}</p>
            </div>
          </Alert>
        </div>
        <section className="space-y-4 border border-ink bg-surface p-3 sm:p-5">
          <h2 className="type-h3 text-ink">{t('teacher.transcript.list')}</h2>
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
      </Page>
    </div>
  )
}
