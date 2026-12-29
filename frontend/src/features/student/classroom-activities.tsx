import { useInterval } from '@/lib/use-interval'
import { Archive, ArrowRight, CalendarClock, Eye, ListChecks, Lock, MessageSquare, Play, Timer } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { Field } from '@/components/vedute/field'
import { InfoHint } from '@/components/vedute/info-hint'
import { Meta } from '@/components/vedute/meta'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { SlidingList } from '@/components/vedute/sliding-list'
import { Stamp } from '@/components/vedute/stamp'
import { StatusChip } from '@/components/vedute/status-chip'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { ClassroomProviderNote } from '@/features/keys/classroom-provider-note'
import { errorText, useI18n, useT } from '@/i18n'
import { daysFromToday, formatDate, formatShortDate } from '@/lib/format'
import type { Available, Conversation, Page, StudentActivity, TopicProgress } from '@/lib/types'
import { useFetch, type FetchState } from '@/lib/use-fetch'
import { studentActivityStatus, type StudentActivityStatus } from './activity-availability'

type ActivityCommands = {
  startingKey?: string
  onStart: (key: string, source: { activity_id: string; topic_id: string }) => void
}

const activityKey = (activity: StudentActivity, topic: TopicProgress) => `a:${activity.id}:${topic.topic_id}`
type TopicActionMode = StudentActivityStatus | 'readonly'

export function ClassroomActivities({
  classroomId, catalog, startError, ...commands
}: ActivityCommands & { classroomId: string; catalog: FetchState<Available>; startError: unknown }) {
  const t = useT()
  const { lang } = useI18n()
  const errorRef = useRef<HTMLDivElement>(null)
  const activities = (catalog.data?.activities ?? []).filter(
    (activity) => activity.classroom_id === classroomId && activity.status !== 'draft' && !activity.is_archived,
  )
  const classroom = activities[0]
  const hasConversations = activities.some((activity) => activity.topics.some((topic) => topic.conversation_id))
  // 只用本人對話的第一頁補足確實配對到的回合數。缺資料的題目仍以 Catalog 進度呈現。
  const { data: progress } = useFetch<Page<Conversation>>(hasConversations ? `/api/conversations?language=${lang}` : null)
  useEffect(() => {
    if (startError) errorRef.current?.scrollIntoView?.({ block: 'nearest' })
  }, [startError])

  return (
    <div className="flex max-w-235 flex-col gap-4">
      <PageHeader title={t('student.available.activities')} crumbs={classroom ? [{ label: classroom.classroom_name }] : undefined} />
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Button asChild variant="quiet">
          <Link to="/">{t('student.classrooms.back')}</Link>
        </Button>
        {classroom && (
          <div className="flex items-center gap-2">
            <ClassroomProviderNote classroomId={classroomId} />
            <InfoHint label={t('common.hint.info')}>{t('classroomAi.privacy')}</InfoHint>
          </div>
        )}
      </div>
      {catalog.error && (
        <Alert kind="error">
          <p>{errorText(t, catalog.error)}</p>
          {catalog.error.requestId && <p className="type-note">{t('common.requestId', { id: catalog.error.requestId })}</p>}
          <Button variant="quiet" onClick={catalog.reload}>{t('common.retry')}</Button>
        </Alert>
      )}
      {startError ? <div ref={errorRef}><Alert kind="error">{errorText(t, startError)}</Alert></div> : null}
      {catalog.loading && !catalog.data ? (
        <SkeletonRegion loadingLabel={t('common.loading')} className="flex flex-col gap-3">
          <DirectoryRowSkeleton /><DirectoryRowSkeleton />
        </SkeletonRegion>
      ) : null}
      {classroom ? (
        <>
          <ClassroomActivityList
            activities={activities} conversations={progress?.items} {...commands}
            guide={!catalog.error && !startError && !commands.startingKey ? { practice: (catalog.data?.topics.length ?? 0) > 0 } : undefined}
          />
        </>
      ) : catalog.data ? <p className="type-body border border-ink-faint p-6">{t('student.classrooms.unavailable')}</p> : null}
    </div>
  )
}

export function ClassroomActivityList({
  activities, conversations = [], archived = false, guide, ...commands
}: ActivityCommands & {
  activities: StudentActivity[]
  conversations?: Conversation[]
  archived?: boolean
  /** 標出首次使用指引的目標；`practice` 表示個人練習有題目可以帶去。 */
  guide?: { practice: boolean }
}) {
  const t = useT()
  const { lang } = useI18n()
  const [now, setNow] = useState(Date.now)
  const [input, setInput] = useState('')
  const [query, setQuery] = useState('')
  const composing = useRef(false)
  useInterval(() => setNow(Date.now()), 30_000)

  const needle = query.trim().toLowerCase()
  const rows = activities.map((activity, index) => ({
    activity, numeral: index + 1, status: studentActivityStatus(activity, now),
  })).filter(({ status }) => status !== 'hidden')
  const matches = ({ activity }: (typeof rows)[number]) =>
    [activity.title, activity.description, ...activity.topics.map((topic) => topic.title)]
      .some((value) => value.toLowerCase().includes(needle))
  const visible = rows.filter(matches)
  const open = visible.filter(({ status }) => status !== 'ended')
  const ended = visible.filter(({ status }) => status === 'ended')
  const next = archived ? undefined : rows
    .filter(({ activity, status }) => status === 'open' && !activity.completed && activity.closes_at && Date.parse(activity.closes_at) > now)
    .map(({ activity }) => ({
      activity,
      topic: activity.topics.find((topic) => topic.conversation_id && topic.conversation_status === 'active')
        ?? activity.topics.find((topic) => !topic.conversation_id),
    }))
    .filter(({ topic }) => topic !== undefined)
    .sort((a, b) => Date.parse(a.activity.closes_at!) - Date.parse(b.activity.closes_at!) || a.activity.id.localeCompare(b.activity.id))[0]
  // 指引指「下一步」大卡；沒有大卡時指第一個可以開始或接著聊的題目，都沒有就說明原因並帶去個人練習
  const guideRow = guide && !next?.topic
    ? rows.filter(({ status }) => status === 'open')
      .flatMap(({ activity }) => activity.topics.map((topic) => ({ topic, key: activityKey(activity, topic) })))
      .find(({ topic }) => !topic.conversation_id || topic.conversation_status === 'active')?.key
    : undefined
  const guideNone = guide?.practice && !next?.topic && !guideRow ? 'no-topic' : undefined
  const byConversation = new Map(conversations.map((conversation) => [conversation.id, conversation]))

  function progressFor(activity: StudentActivity, topic: TopicProgress) {
    const progress = topic.conversation_id ? byConversation.get(topic.conversation_id) : undefined
    return progress?.activity_id === activity.id && progress.topic_id === topic.topic_id ? progress : undefined
  }

  function dateLabel(status: StudentActivityStatus, date: string) {
    const short = formatShortDate(date, lang, now)
    if (status === 'upcoming') return t('student.activities.opensAt', { date: short })
    if (status !== 'open') return t('student.activities.deadline', { date: short })
    const days = daysFromToday(date, now)
    return days <= 0
      ? t('student.activities.deadlineToday', { date: short })
      : t('student.activities.deadlineIn', { date: short, days })
  }

  function nextDueLabel(date: string) {
    const days = daysFromToday(date, now)
    return days <= 0 ? t('student.activities.nextDueToday') : t('student.activities.nextDue', { days })
  }

  function renderRows(items: typeof rows, guideName?: string) {
    if (!items.length) return <p role="status" data-guide={guideName} className="type-note text-ink-soft">{t(needle ? 'student.available.noMatch' : 'student.available.noActivities')}</p>
    return (
      <SlidingList role="list" data-guide={guideName} className="flex flex-col gap-3">
        {items.map(({ activity, numeral, status }) => {
          const active = !archived && status === 'open'
          const upcoming = !archived && status === 'upcoming'
          const mainTopic = activity.topics.length === 1 ? activity.topics[0] : undefined
          const date = status === 'upcoming' ? activity.opens_at : activity.closes_at
          const label = t(status === 'upcoming' ? 'student.activities.upcoming' : status === 'ended' ? 'student.activities.ended' : activity.completed ? 'student.available.completed' : 'student.activities.open')
          const progress = mainTopic ? progressFor(activity, mainTopic) : undefined
          const mode: TopicActionMode = archived ? 'readonly' : status
          return (
            <li key={activity.id} data-guide={mainTopic && guideRow === activityKey(activity, mainTopic) ? 'topic' : undefined}>
              <DirectoryRow
                tone={active ? 'active' : 'ended'}
                stamp={<Stamp prefix="ΠΡΑΞ." numeral={numeral} tone={active ? 'aerugo' : 'paper'} />}
                title={
                  <h2 className="wrap-anywhere">
                    {mainTopic && mode !== 'readonly' && !upcoming ? <TopicTitleLink activity={activity} topic={mainTopic}>{activity.title}</TopicTitleLink> : activity.title}
                  </h2>
                }
                status={<StatusChip tone={active ? 'active' : 'inactive'}>{label}</StatusChip>}
                meta={
                  <>
                    {(mainTopic?.title_pending || activity.title_pending) && (
                      <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint>
                    )}
                    {date && <Meta variant="bibliographic" icon={CalendarClock} value={dateLabel(status, date)} />}
                    {!mainTopic && <Meta variant="bibliographic" icon={ListChecks} value={t('student.available.progress', { done: activity.topics.filter((topic) => topic.summary_ready).length, total: activity.topics.length })} />}
                    {progress && <Meta variant="bibliographic" icon={MessageSquare} value={t('student.activities.round', { count: progress.turn_count })} />}
                  </>
                }
                actions={mainTopic ? (
                  <TopicButton activity={activity} topic={mainTopic} mode={mode} {...commands} />
                ) : upcoming ? <Button variant="quiet" disabled><Lock aria-hidden />{label}</Button> : null}
              />
              {!mainTopic && activity.topics.length > 0 && (
                <ul role="list" aria-label={activity.title} className="flex flex-col gap-2 px-4 pt-2">
                  {activity.topics.map((topic) => {
                    const topicProgress = progressFor(activity, topic)
                    return (
                    <li key={topic.topic_id} data-guide={guideRow === activityKey(activity, topic) ? 'topic' : undefined} className="flex flex-wrap items-center justify-between gap-2 border-b border-ink-faint pb-2">
                      <div className="min-w-0">
                        <h3 className="type-body-strong wrap-anywhere">
                          {mode !== 'readonly' && !upcoming ? <TopicTitleLink activity={activity} topic={topic}>{topic.title}</TopicTitleLink> : topic.title}
                        </h3>
                        {topic.title_pending && <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint>}
                        {topicProgress && <Meta variant="bibliographic" icon={MessageSquare} value={t('student.activities.round', { count: topicProgress.turn_count })} />}
                      </div>
                      {!upcoming && <TopicButton activity={activity} topic={topic} mode={mode} {...commands} />}
                    </li>
                    )
                  })}
                </ul>
              )}
            </li>
          )
        })}
      </SlidingList>
    )
  }

  return (
    <>
      {archived && (
        <Alert className="bg-paper px-4 py-3">
          <p className="flex items-center gap-2"><Archive aria-hidden className="size-4 shrink-0" />{t('student.activities.readOnly')}</p>
        </Alert>
      )}
      {next?.topic && (
        <section aria-label={t('student.activities.next')} data-guide={guide ? 'topic' : undefined} className="flex flex-col gap-3 border border-ochra bg-ochra-wash p-4 text-ink md:p-6">
          <Meta variant="bibliographic" icon={Timer} value={nextDueLabel(next.activity.closes_at!)} />
          <h2 className="type-h2 wrap-anywhere">{next.topic.title}</h2>
          {next.activity.title !== next.topic.title && <p className="type-note wrap-anywhere text-ink-soft">{next.activity.title}</p>}
          {next.activity.description && <p className="type-body whitespace-pre-line wrap-anywhere">{next.activity.description}</p>}
          <Meta variant="bibliographic" icon={CalendarClock} value={t('student.activities.deadline', { date: formatDate(next.activity.closes_at, lang) })} />
          <div className="flex flex-col md:items-start">
            <TopicButton activity={next.activity} topic={next.topic} mode="open" {...commands} />
          </div>
        </section>
      )}
      <div className="max-w-sm">
        <Field type="search" className="min-h-11" hideLabel label={t('student.available.searchLabel')}
          placeholder={t('student.available.searchPlaceholder')} value={input}
          onCompositionStart={() => { composing.current = true }}
          onCompositionEnd={(event) => {
            composing.current = false
            setInput(event.currentTarget.value)
            setQuery(event.currentTarget.value)
          }}
          onChange={(event) => {
            const value = event.currentTarget.value
            setInput(value)
            if (!composing.current && !(event.nativeEvent as InputEvent).isComposing) setQuery(value)
          }}
        />
      </div>
      {archived ? renderRows(visible) : (
        <Tabs defaultValue="open">
          <div className="flex items-center justify-between gap-3">
            <TabsList aria-label={t('student.available.activities')}>
              <TabsTrigger value="open">{t('student.activities.openCount', { count: open.length })}</TabsTrigger>
              <TabsTrigger value="ended">{t('student.activities.endedCount', { count: ended.length })}</TabsTrigger>
            </TabsList>
            <InfoHint kind="warn" label={t('common.hint.warn')}>{t('student.activities.incompleteHistory')}</InfoHint>
          </div>
          <TabsContent value="open">{renderRows(open, guideNone)}</TabsContent>
          <TabsContent value="ended">{renderRows(ended)}</TabsContent>
        </Tabs>
      )}
    </>
  )
}

function TopicTitleLink({ activity, topic, children }: { activity: StudentActivity; topic: TopicProgress; children: ReactNode }) {
  return (
    <Link
      to={`/topics/${encodeURIComponent(topic.topic_id)}?${new URLSearchParams({ activity: activity.id })}`}
      className="vedute-title-link"
    >
      {children}
    </Link>
  )
}

function TopicButton({
  activity, topic, mode, startingKey, onStart,
}: ActivityCommands & { activity: StudentActivity; topic: TopicProgress; mode: TopicActionMode }) {
  const t = useT()
  const key = activityKey(activity, topic)
  if (mode === 'upcoming') return <Button variant="quiet" disabled><Lock aria-hidden />{t('student.activities.upcoming')}</Button>
  if (topic.conversation_id) {
    const label = mode === 'readonly' ? t('student.activities.review') : topic.conversation_status === 'ended' ? t('chat.list.viewSummary') : t('chat.list.resume')
    return (
      <Button asChild variant={mode === 'open' && topic.conversation_status === 'active' ? 'primary' : 'quiet'}>
        <Link to={`/conversations/${encodeURIComponent(topic.conversation_id)}`} aria-label={t('student.activities.actionNamed', { action: label, title: topic.title })}>
          {label} {mode === 'readonly' ? <Eye aria-hidden /> : <ArrowRight aria-hidden />}
        </Link>
      </Button>
    )
  }
  if (mode !== 'open') return null
  return (
    <Button disabled={startingKey !== undefined}
      aria-label={startingKey === key ? undefined : t('student.available.startNamed', { title: topic.title })}
      onClick={() => {
        if (studentActivityStatus(activity, Date.now()) === 'open') onStart(key, { activity_id: activity.id, topic_id: topic.topic_id })
      }}>
      {t(startingKey === key ? 'student.available.starting' : 'student.available.start')} <Play aria-hidden />
    </Button>
  )
}
