import { useState, type FormEvent } from 'react'
import { CalendarDays, Eye, IdCard, Lightbulb, ShieldCheck, type LucideIcon } from 'lucide-react'
import { Link, useLocation, useNavigate } from 'react-router'
import { useAccountLanguage } from '@/auth/auth-context'
import { Page } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { Meta } from '@/components/vedute/meta'
import { Select } from '@/components/vedute/select'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { useClassroomsBase } from '@/features/classrooms/use-base'
import { useWatchedJob } from '@/features/jobs/use-watched-job'
import { api, isApiError, isInvalidCursor } from '@/lib/api'
import { wakeAiJobs } from '@/lib/ai-jobs-events'
import { translateInBrowser } from '@/lib/browser-translator'
import { LIMITS, overLimit } from '@/lib/limits'
import { formatDate } from '@/lib/format'
import { errorText, useI18n, useT } from '@/i18n'
import type { Classroom, Page as PageResult, SummaryTranslation, TeacherSummary, Topic } from '@/lib/types'
import { useOnDeviceTranslation } from '@/lib/use-on-device-translation'
import { useFetch } from '@/lib/use-fetch'

function SummaryField({ icon: Icon, label, value }: { icon: LucideIcon; label: string; value: string | null }) {
  const t = useT()
  return (
    <div className="relative min-h-9 space-y-1 pl-12">
      <dt className="type-body-strong text-ink">
        <span className="absolute top-0 left-0 flex size-9 items-center justify-center border border-ink-faint bg-paper text-ink" aria-hidden="true">
          <Icon size={18} strokeWidth={1.5} />
        </span>
        {label}
      </dt>
      <dd className="type-body whitespace-pre-line text-ink">{value || t('teacher.summaries.none')}</dd>
    </div>
  )
}

export function SummaryFeedback({ loading, error, onRetry, empty }: {
  loading: boolean; error?: unknown; onRetry?: () => void; empty?: string
}) {
  const t = useT()
  if (error) {
    return (
      <Alert kind="error" className="wrap-anywhere">
        <p>{errorText(t, error)}</p>
        {isApiError(error) && error.requestId ? <p>{t('common.requestId', { id: error.requestId })}</p> : null}
        {onRetry && <Button variant="quiet" className="mt-2" onClick={onRetry}>{t('common.retry')}</Button>}
      </Alert>
    )
  }
  if (loading) {
    return (
      <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-4">
        <Skeleton className="h-8 w-2/5" />
        <Skeleton className="h-24 w-full" />
        <Skeleton className="h-24 w-full" />
      </SkeletonRegion>
    )
  }
  return empty ? <p className="type-body border border-dashed border-ink-faint p-6 text-center text-ink-soft">{empty}</p> : null
}

export function SummaryCard({ row, linkStudent = true, linkState, showTopic = true }: {
  row: TeacherSummary; linkStudent?: boolean; linkState?: SummariesState; showTopic?: boolean
}) {
  const t = useT()
  const base = useClassroomsBase()
  const { lang } = useI18n()
  const [translation, setTranslation] = useState<SummaryTranslation | null>(null)
  const [showOriginal, setShowOriginal] = useState(false)
  const [translating, setTranslating] = useState(false)
  const [translationError, setTranslationError] = useState<unknown>(null)
  const { running: jobRunning, watch } = useWatchedJob(
    'summary_translation_view',
    (scope) => scope.conversation_id === row.conversation_id,
    (outcome) => {
      if (!outcome.ok) return setTranslationError(outcome.error)
      api.post<SummaryTranslation>(`/api/summaries/${row.conversation_id}/translation`).then(
        (result) => {
          setTranslation(result)
          setShowOriginal(false)
        },
        setTranslationError,
      )
    },
  )
  const saved = row.translation?.language === lang ? row.translation : null
  const current = saved ?? (translation?.language === lang ? translation : null)
  const shown = showOriginal ? null : current
  const visible = shown ?? row
  const masked = row.stance === 'message' && row.reasons === 'message'

  const claim = useOnDeviceTranslation(
    row.language,
    lang,
    shown && !masked && row.claim && row.claim !== 'message' ? [row.claim] : undefined,
  )?.[0]
  const waiting = translating || jobRunning

  async function translate() {
    setTranslating(true)
    setTranslationError(null)
    try {
      const local = await translateInBrowser(row.language, lang, [row.stance ?? '', row.reasons ?? ''])
      const [stance, reasons] = local ?? []
      if (stance !== undefined && reasons !== undefined) {
        setTranslation({ language: lang, stance, reasons })
        setShowOriginal(false)
        return
      }
      const result = await api.post<SummaryTranslation | { job_id: string }>(`/api/summaries/${row.conversation_id}/translation`)
      if ('job_id' in result) {
        watch(result.job_id)
        wakeAiJobs()
      } else {
        setTranslation(result)
        setShowOriginal(false)
      }
    } catch (error) {
      setTranslationError(error)
    } finally {
      setTranslating(false)
    }
  }

  const endedAt = row.ended_at ? (
    <Meta icon={CalendarDays} variant="bibliographic" value={t('teacher.summaries.endedAt', { date: formatDate(row.ended_at, lang) })} />
  ) : null

  return (
    <li className="min-w-0 space-y-3 border border-ink bg-surface px-4 py-5 wrap-anywhere sm:px-6">
      {linkStudent ? (
        <div className="flex flex-col gap-x-6 gap-y-3 sm:flex-row sm:items-start sm:justify-between">
          <div className="min-w-0 space-y-1">
            <p className="type-h3 text-ink">
              <Link to={`${base}/${row.classroom_id}/students/${row.student_user_id}`} state={linkState} className="vedute-title-link">
                {row.student_name ?? t('teacher.summaries.unnamed')}
              </Link>
            </p>
            <p className="type-note text-ink-soft">{row.student_email}</p>
            {row.student_number && <Meta icon={IdCard} value={row.student_number} variant="bibliographic" />}
          </div>
          <div className="min-w-0 space-y-1 sm:text-right">
            {showTopic && <p className="type-body-strong text-ink">{row.title}</p>}
            {endedAt}
          </div>
        </div>
      ) : (
        <div className="space-y-1">
          <h3 className="type-h3 text-ink">{row.title}</h3>
          {endedAt}
        </div>
      )}
      {row.claim && (
        <p className="type-body-strong border-l-3 border-ink bg-paper p-4 text-ink">
          {shown && !claim && row.language !== lang && !masked && (
            <span className="type-note mr-2 text-ink-soft">{t('teacher.summaries.original')}</span>
          )}
          {claim ?? row.claim}
        </p>
      )}
      <dl className="space-y-4">
        <SummaryField icon={ShieldCheck} label={t('teacher.summaries.stance')} value={visible.stance} />
        <SummaryField icon={Lightbulb} label={t('teacher.summaries.reasons')} value={visible.reasons} />
      </dl>
      {row.translation_pending && !current && (
        <p role="status" className="type-note text-ink-soft">{t('chat.summary.translationPending')}</p>
      )}
      {translationError ? <Alert kind="error">{errorText(t, translationError)}</Alert> : null}
      <div className="flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:justify-end">
        {shown ? (
          <Button type="button" variant="quiet" onClick={() => setShowOriginal(true)}>{t('teacher.summaries.showOriginal')}</Button>
        ) : row.language !== lang && !masked ? (
          <Button variant="quiet" disabled={waiting} onClick={() => current ? setShowOriginal(false) : void translate()}>
            {waiting ? t('teacher.summaries.translating') : t('teacher.summaries.translate')}
          </Button>
        ) : null}
        <Button asChild variant="quiet" className="whitespace-normal">
          <Link to={`${base}/${row.classroom_id}/conversations/${row.conversation_id}`}>
            <Eye aria-hidden />{t('teacher.summaries.viewTranscript')}
          </Link>
        </Button>
      </div>
    </li>
  )
}

type Filters = { classroom: string; topic: string; search: string }
const initialFilters: Filters = { classroom: '', topic: '', search: '' }

/** 篩選與頁數存在瀏覽紀錄的 state，返回時還在；不放進網址，因為搜尋字串可能是學生姓名或電子郵件。 */
export type SummariesState = { summaries: { filters: Filters; cursors: (string | null)[] } }

function SummaryFilters({ filters, onChange }: { filters: Filters; onChange: (changes: Partial<Filters>) => void }) {
  const t = useT()
  const { lang } = useI18n()
  const classrooms = useFetch<Classroom[]>('/api/classrooms')
  const topics = useFetch<Topic[]>('/api/topics')
  // 後端以原標題比對，畫面顯示目前語言的譯名
  const titles = new Map((topics.data ?? []).map(topic => [topic.title, topic.translations?.[lang]?.title ?? topic.title]))
  const error = classrooms.error ?? topics.error
  if (error) {
    return <SummaryFeedback loading={false} error={error} onRetry={() => {
      if (classrooms.error) classrooms.reload()
      if (topics.error) topics.reload()
    }} />
  }
  if (classrooms.loading || topics.loading) {
    return (
      <div aria-busy="true" className="grid gap-2 sm:grid-cols-2">
        <Skeleton className="h-11" />
        <Skeleton className="h-11" />
      </div>
    )
  }
  return (
    <div className="grid gap-2 sm:grid-cols-2">
      <Select label={t('teacher.summaries.filterClassroom')} value={filters.classroom || 'all'}
        options={[
          { value: 'all', label: t('teacher.summaries.allClassrooms') },
          ...(classrooms.data ?? []).map(room => ({ value: room.id, label: room.name })),
        ]}
        onValueChange={value => onChange({ classroom: value === 'all' ? '' : value })} />
      <Select label={t('teacher.summaries.filterTopic')} value={filters.topic ? `title:${filters.topic}` : 'all'}
        options={[
          { value: 'all', label: t('teacher.summaries.allTopics') },
          ...[...titles].map(([title, label]) => ({ value: `title:${title}`, label })),
        ]}
        onValueChange={value => onChange({ topic: value === 'all' ? '' : value.slice('title:'.length) })} />
    </div>
  )
}

export function SummariesPage() {
  const t = useT()
  const accountLanguage = useAccountLanguage()
  const { lang } = useI18n()
  const navigate = useNavigate()
  const saved = (useLocation().state as SummariesState | null)?.summaries
  const [{ filters, cursors }, setSummaries] = useState(saved ?? { filters: initialFilters, cursors: [null] })
  const [draft, setDraft] = useState(filters.search)
  const filtered = Boolean(filters.classroom || filters.topic || filters.search)
  const cursor = cursors.at(-1) ?? null

  // 路由更新會延後，連續換條件時要先更新畫面，下一次才不會拿到舊條件
  function show(summaries: SummariesState['summaries']) {
    setSummaries(summaries)
    void navigate('.', { replace: true, state: { summaries } satisfies SummariesState })
  }

  function change(changes: Partial<Filters>) {
    show({ filters: { ...filters, ...changes }, cursors: [null] })
  }

  function submit(e: FormEvent) {
    e.preventDefault()
    if (!overLimit(draft, LIMITS.search)) change({ search: draft.trim() })
  }

  function clear() {
    setDraft('')
    change(initialFilters)
  }

  return (
    <Page title={t('teacher.summaries.title')} hint={t('teacher.summaries.privacyNote')} hintKind="ai">
      <SummaryFilters filters={filters} onChange={change} />
      <form role="search" onSubmit={submit} className="flex flex-wrap items-end gap-2">
        <div className="min-w-0 flex-1">
          <Field id="summaries-search" label={t('teacher.summaries.searchLabel')} type="search"
            limit={LIMITS.search} value={draft} onChange={(e) => setDraft(e.target.value)} />
        </div>
        <Button type="submit" variant="quiet" disabled={overLimit(draft, LIMITS.search)}>{t('teacher.summaries.search')}</Button>
        {filtered && <Button type="button" variant="quiet" onClick={clear}>{t('teacher.summaries.clearFilters')}</Button>}
      </form>
      {accountLanguage ? (
        <SummaryList
          key={JSON.stringify([filters, cursor, accountLanguage, lang])}
          filters={filters}
          cursor={cursor}
          linkState={{ summaries: { filters, cursors } }}
          language={lang}
          onNext={(next) => show({ filters, cursors: [...cursors, next] })}
          onPrevious={cursors.length > 1 ? () => show({ filters, cursors: cursors.slice(0, -1) }) : undefined}
          onRestart={() => show({ filters, cursors: [null] })}
        />
      ) : <SummaryFeedback loading />}
    </Page>
  )
}

function summariesPath({ classroom, topic, search }: Filters, cursor: string | null, language: string): string {
  const params = new URLSearchParams({ language })
  if (classroom) params.set('classroom_id', classroom)
  if (topic) params.set('topic', topic)
  if (search) params.set('q', search)
  if (cursor) params.set('cursor', cursor)
  const query = params.toString()
  return `/api/summaries${query ? `?${query}` : ''}`
}

function SummaryList({
  filters,
  cursor,
  linkState,
  language,
  onNext,
  onPrevious,
  onRestart,
}: {
  filters: Filters
  cursor: string | null
  linkState: SummariesState
  language: string
  onNext: (cursor: string) => void
  onPrevious?: () => void
  onRestart: () => void
}) {
  const t = useT()
  const summaries = useFetch<PageResult<TeacherSummary>>(summariesPath(filters, cursor, language))
  const invalidFilter = summaries.error?.code === 'invalid_filter'
  const data = summaries.data?.items
  const nextCursor = summaries.data?.next_cursor

  return (
    <>
      <SummaryFeedback
        loading={summaries.loading && !data}
        error={summaries.error}
        onRetry={invalidFilter ? undefined : isInvalidCursor(summaries.error) ? onRestart : summaries.reload}
        empty={data?.length === 0 ? t(filters.classroom || filters.topic || filters.search ? 'teacher.summaries.noMatch' : 'teacher.summaries.empty') : undefined}
      />
      {data && data.length > 0 ? (
        <ul className="space-y-3">
          {data.map((r) => (
            <SummaryCard key={r.conversation_id} row={r} linkState={linkState} />
          ))}
        </ul>
      ) : null}
      {onPrevious || nextCursor ? (
        <div className="flex gap-2">
          {onPrevious ? (
            <Button type="button" variant="quiet" onClick={onPrevious}>
              {t('teacher.summaries.previous')}
            </Button>
          ) : null}
          {nextCursor ? (
            <Button type="button" variant="quiet" disabled={summaries.loading} onClick={() => onNext(nextCursor)}>
              {t('teacher.summaries.next')}
            </Button>
          ) : null}
        </div>
      ) : null}
    </>
  )
}
