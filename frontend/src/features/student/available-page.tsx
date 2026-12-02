import { type ReactNode, useEffect, useId, useRef, useState } from 'react'
import { Link, useLocation, useNavigate } from 'react-router'
import { EmptyBlock, ErrorBlock, LoadingBlock, PageHeader } from '@/components/page'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { errorText, useI18n, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import type { Available, Conversation, Page, StudentActivity, TopicProgress } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { ClassroomProviderNote } from '@/features/keys/classroom-provider-note'

type Source = { activity_id: string; topic_id: string } | { topic_id: string }

type Item =
  | { kind: 'activity'; key: string; activity: StudentActivity }
  | { kind: 'topic'; key: string; title: string; titlePending?: boolean; description: string; source: Source }

function searchTexts(i: Item): string[] {
  return i.kind === 'activity'
    ? [i.activity.title, i.activity.description, ...i.activity.topics.map((x) => x.title)]
    : [i.title, i.description]
}

async function hasArchivedConversation(activityId: string): Promise<boolean> {
  try {
    const page = await api.get<Page<Conversation>>(
      `/api/conversations?archived=true&activity_id=${encodeURIComponent(activityId)}&limit=1`,
    )
    return page.items.length > 0
  } catch {
    return false
  }
}

export function AvailablePage() {
  const t = useT()
  const { lang } = useI18n()
  const navigate = useNavigate()
  const { hash } = useLocation()
  const [query, setQuery] = useState('')
  const { data, error, loading, reload } = useFetch<Available>(`/api/catalog?language=${lang}`)
  const [startingKey, setStartingKey] = useState<string>()
  const [startError, setStartError] = useState<unknown>()
  const busy = useRef(false)
  const errorRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (startError) errorRef.current?.scrollIntoView?.({ block: 'nearest' })
  }, [startError])

  const wasPracticeRef = useRef(false)
  useEffect(() => {
    if (!data) return
    if (hash === '#practice') {
      wasPracticeRef.current = true
      document.getElementById('practice')?.scrollIntoView?.({ block: 'start' })
    } else if (wasPracticeRef.current) {
      wasPracticeRef.current = false
      document.documentElement.scrollIntoView?.({ block: 'start' })
    }
  }, [hash, data])

  async function start(key: string, source: Source) {
    if (busy.current) return
    busy.current = true
    setStartingKey(key)
    setStartError(undefined)
    try {
      const created = await api.post<Conversation>('/api/conversations', source)
      navigate(`/conversations/${created.id}`)
    } catch (e) {
      if (isApiError(e) && e.code === 'activity_already_started' && 'activity_id' in source) {
        if (await hasArchivedConversation(source.activity_id)) {
          navigate('/conversations?archived=true')
          return
        }
      }
      setStartError(e)
      reload()
    } finally {
      busy.current = false
      setStartingKey(undefined)
    }
  }

  const needle = query.trim().toLowerCase()
  const matches = (i: Item) => !needle || searchTexts(i).some((v) => v.toLowerCase().includes(needle))
  const activities = (data?.activities ?? [])
    .map((a): Item => ({ kind: 'activity', key: `a:${a.id}`, activity: a }))
    .filter(matches)
  const byClassroom = new Map<string, { id: string; name: string; items: Item[] }>()
  for (const item of activities) {
    if (item.kind !== 'activity') continue
    const { classroom_id: id, classroom_name: name } = item.activity
    const group = byClassroom.get(id) ?? { id, name, items: [] }
    group.items.push(item)
    byClassroom.set(id, group)
  }
  const classrooms = [...byClassroom.values()].sort((x, y) => x.name.localeCompare(y.name, lang) || x.id.localeCompare(y.id))
  const topics = (data?.topics ?? [])
    .map(
      (x): Item => ({
        kind: 'topic',
        key: `t:${x.id}`,
        title: x.title,
        titlePending: x.title_pending,
        description: x.description,
        source: { topic_id: x.id },
      }),
    )
    .filter(matches)

  let body
  if (!data && loading) body = <LoadingBlock />
  else if (!data) body = <ErrorBlock error={error} onRetry={reload} />
  else if (data.activities.length === 0 && data.topics.length === 0)
    body = <EmptyBlock>{t('student.available.empty')}</EmptyBlock>
  else
    body = (
      <div className="flex flex-col gap-6">
        {error ? <ErrorBlock error={error} onRetry={reload} /> : null}
        <Block title={t('student.available.activities')}>
          {classrooms.length === 0 ? (
            <EmptyBlock>{needle ? t('student.available.noMatch') : t('student.available.noActivities')}</EmptyBlock>
          ) : (
            classrooms.map((c) => (
              <div key={c.id} className="flex flex-col gap-1">
                <Section title={c.name} level={3} emptyText="" items={c.items} startingKey={startingKey} onStart={start} layout="grid" />
                <ClassroomProviderNote classroomId={c.id} />
              </div>
            ))
          )}
        </Block>
        <div id="practice" className="scroll-mt-16">
          <Section
            title={t('student.available.topics')}
            emptyText={needle ? t('student.available.noMatch') : t('student.available.noTopics')}
            items={topics}
            startingKey={startingKey}
            onStart={start}
            layout="list"
          />
        </div>
      </div>
    )

  return (
    <div className="flex flex-col gap-6">
      <PageHeader title={t('student.available.title')} description={t('student.available.subtitle')} />
      <p className="text-muted-foreground text-xs">{t('classroomAi.privacy')}</p>
      <div>
        <label htmlFor="available-search" className="sr-only">
          {t('student.available.searchLabel')}
        </label>
        <Input
          id="available-search"
          type="search"
          className="h-10 max-w-[360px]"
          placeholder={t('student.available.searchPlaceholder')}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </div>
      {startError ? (
        <div ref={errorRef}>
          <Alert variant="destructive" role="alert">
            <AlertTitle>{errorText(t, startError)}</AlertTitle>
          </Alert>
        </div>
      ) : null}
      {body}
    </div>
  )
}

const HEADING = {
  2: { tag: 'h2', className: 'text-lg leading-7 font-medium' },
  3: { tag: 'h3', className: 'text-muted-foreground text-sm font-medium' },
} as const

type BlockProps = {
  title: string
  level?: 2 | 3
  children: ReactNode
}

function Block({ title, level = 2, children }: BlockProps) {
  const headingId = useId()
  const { tag: Heading, className } = HEADING[level]
  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <Heading id={headingId} className={className}>
        {title}
      </Heading>
      {children}
    </section>
  )
}

type SectionProps = {
  title: string
  level?: 2 | 3
  emptyText: string
  items: Item[]
  startingKey: string | undefined
  onStart: (key: string, source: Source) => void
  layout: 'grid' | 'list'
}

function Section({ title, level, emptyText, items, startingKey, onStart, layout }: SectionProps) {
  const t = useT()
  return (
    <Block title={title} level={level}>
      {items.length === 0 ? (
        <EmptyBlock>{emptyText}</EmptyBlock>
      ) : (
        <ul className={layout === 'grid' ? 'grid gap-4 md:grid-cols-2' : 'flex flex-col gap-4'}>
          {items.map((item) => (
            <li key={item.key} className="min-w-0">
              {item.kind === 'activity' ? (
                <ActivityCard activity={item.activity} startingKey={startingKey} onStart={onStart} />
              ) : (
                <article className="bg-background flex h-full flex-col justify-between gap-3 rounded-xl border p-5 break-words">
                  <div className="flex min-w-0 flex-col gap-1">
                    <span className="font-medium">{item.title}</span>
                    {item.titlePending && <small>{t('admin.dimensions.translationPending')}</small>}
                    <span className="text-muted-foreground text-xs">
                      {t('student.available.bank')}
                    </span>
                  </div>
                  <div className="flex items-center justify-end gap-3">
                    <Link to={`/topics/${encodeURIComponent(item.source.topic_id)}`} className="text-sm underline" aria-label={t('student.available.viewTopicNamed', { title: item.title })}>
                      {t('student.available.viewTopic')}
                    </Link>
                    <Button
                      variant="outline"
                      onClick={() => onStart(item.key, item.source)}
                      disabled={startingKey !== undefined}
                      aria-label={t('student.available.startPracticeNamed', { title: item.title })}
                    >
                      {startingKey === item.key ? t('student.available.starting') : t('student.available.startPractice')}
                    </Button>
                  </div>
                </article>
              )}
            </li>
          ))}
        </ul>
      )}
    </Block>
  )
}

type ActivityCardProps = {
  activity: StudentActivity
  startingKey: string | undefined
  onStart: (key: string, source: Source) => void
}

function ActivityCard({ activity, startingKey, onStart }: ActivityCardProps) {
  const t = useT()
  const navigate = useNavigate()
  const done = activity.topics.filter((x) => x.summary_ready).length
  return (
    <article className="bg-background flex h-full flex-col gap-3 rounded-xl border p-5 break-words">
      <div className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <span className="font-medium">{activity.title}</span>
          {activity.title_pending && <small>{t('admin.dimensions.translationPending')}</small>}
          {activity.description ? (
            <span className="text-muted-foreground text-xs whitespace-pre-line">{activity.description}</span>
          ) : null}
          {activity.description_pending && <small>{t('admin.dimensions.translationPending')}</small>}
        </div>
        <span className="text-muted-foreground shrink-0 text-xs">
          {t(activity.completed ? 'student.available.completed' : 'student.available.openNow')}
        </span>
      </div>
      <p className="text-xs font-medium">{t('student.available.progress', { done, total: activity.topics.length })}</p>
      <ul className="flex flex-col gap-2">
        {activity.topics.map((topic) => {
          const key = `a:${activity.id}:${topic.topic_id}`
          return (
            <li key={topic.topic_id} className="flex items-center justify-between gap-3 rounded-lg border p-3">
              <div className="flex min-w-0 flex-col gap-0.5">
                <span className="text-sm">{topic.title}</span>
                {topic.title_pending && <small>{t('admin.dimensions.translationPending')}</small>}
                <span className="text-muted-foreground text-xs">{t(topicStatusKey(topic))}</span>
                <Link
                  to={`/topics/${encodeURIComponent(topic.topic_id)}?activity=${encodeURIComponent(activity.id)}`}
                  className="text-xs underline"
                  aria-label={t('student.available.viewTopicNamed', { title: topic.title })}
                >
                  {t('student.available.viewTopic')}
                </Link>
              </div>
              <TopicAction
                topic={topic}
                starting={startingKey === key}
                disabled={startingKey !== undefined}
                onStart={() => onStart(key, { activity_id: activity.id, topic_id: topic.topic_id })}
                onOpen={(id) => navigate(`/conversations/${id}`)}
              />
            </li>
          )
        })}
      </ul>
    </article>
  )
}

function topicStatusKey(topic: TopicProgress) {
  if (topic.summary_ready) return 'student.available.topicDone'
  if (topic.conversation_status === 'ended') return 'student.available.topicEnded'
  if (topic.conversation_id) return 'chat.status.active'
  return 'student.available.topicNotStarted'
}

function TopicAction({
  topic,
  starting,
  disabled,
  onStart,
  onOpen,
}: {
  topic: TopicProgress
  starting: boolean
  disabled: boolean
  onStart: () => void
  onOpen: (conversationId: string) => void
}) {
  const t = useT()
  const conversationId = topic.conversation_id
  if (!conversationId) {
    return (
      <Button size="sm" onClick={onStart} disabled={disabled} aria-label={t('student.available.startNamed', { title: topic.title })}>
        {starting ? t('student.available.starting') : t('student.available.start')}
      </Button>
    )
  }
  const ended = topic.conversation_status === 'ended'
  return (
    <Button
      size="sm"
      variant="outline"
      onClick={() => onOpen(conversationId)}
      aria-label={t(ended ? 'student.available.viewSummaryNamed' : 'student.available.continueNamed', { title: topic.title })}
    >
      {t(ended ? 'chat.list.viewSummary' : 'student.available.continue')}
    </Button>
  )
}
