import { type ReactNode, useEffect, useId, useRef, useState } from 'react'
import { Link, useMatch, useNavigate, useParams } from 'react-router'
import { EmptyBlock, ErrorBlock, LoadingBlock, PageHeader } from '@/components/page'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Button as VeduteButton } from '@/components/vedute/button'
import { errorText, useI18n, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import type { Available, Conversation, Page, StudentActivity, TopicProgress } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { ClassroomProviderNote } from '@/features/keys/classroom-provider-note'

type Source = { activity_id: string; topic_id: string } | { topic_id: string }

type Item =
  | { kind: 'activity'; key: string; activity: StudentActivity }
  | { kind: 'topic'; key: string; title: string; titlePending?: boolean; description: string; source: Source }

/** 搜尋比對的文字：活動含每題標題。 */
function searchTexts(i: Item): string[] {
  return i.kind === 'activity'
    ? [i.activity.title, i.activity.description, ...i.activity.topics.map((x) => x.title)]
    : [i.title, i.description]
}

/** 自己是否有封存的對話屬於這個活動；查不到（含請求失敗）就當作沒有。 */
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

export function ClassroomActivitiesPage() {
  const { classroomId } = useParams()
  return <AvailablePage key={classroomId} classroomId={classroomId} />
}

/** 沿用既有活動操作，教室路由只顯示該教室的可選活動。 */
export function AvailablePage({ classroomId }: { classroomId?: string } = {}) {
  const t = useT()
  const { lang } = useI18n()
  const navigate = useNavigate()
  const [query, setQuery] = useState('')
  const { data, error, loading, reload } = useFetch<Available>(`/api/catalog?language=${lang}`)
  const [startingKey, setStartingKey] = useState<string>()
  const [startError, setStartError] = useState<unknown>()
  const busy = useRef(false)
  const errorRef = useRef<HTMLDivElement>(null)

  // 錯誤出現時捲到可見處（卡片可能在畫面外）
  useEffect(() => {
    if (startError) errorRef.current?.scrollIntoView?.({ block: 'nearest' })
  }, [startError])

  async function start(key: string, source: Source) {
    if (busy.current) return // 防止連點建立兩場對話
    busy.current = true
    setStartingKey(key)
    setStartError(undefined)
    try {
      const created = await api.post<Conversation>('/api/conversations', source)
      navigate(`/conversations/${created.id}`)
    } catch (e) {
      // 這個活動的對話被自己封存了：清單預設看不到它，直接帶去「已封存」檢視
      if (isApiError(e) && e.code === 'activity_already_started' && 'activity_id' in source) {
        if (await hasArchivedConversation(source.activity_id)) {
          navigate('/conversations?archived=true')
          return
        }
      }
      setStartError(e)
      reload() // 來源可能剛被關閉，重新載入清單
    } finally {
      busy.current = false
      setStartingKey(undefined)
    }
  }

  const needle = query.trim().toLowerCase()
  const matches = (i: Item) => !needle || searchTexts(i).some((v) => v.toLowerCase().includes(needle))
  const sourceActivities = data?.activities ?? []
  const scopedActivities = classroomId === undefined
    ? sourceActivities
    : sourceActivities.filter((activity) => activity.classroom_id === classroomId)
  const classroom = classroomId === undefined ? undefined : scopedActivities[0]
  const activities = scopedActivities
    .map((a): Item => ({ kind: 'activity', key: `a:${a.id}`, activity: a }))
    .filter(matches)
  // 依教室分組，每組以教室名稱為標題（S-14）；組依教室名稱排序，發布新活動不會讓整組換位置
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
  else if (classroomId !== undefined && !classroom)
    body = <EmptyBlock>{t('student.classrooms.unavailable')}</EmptyBlock>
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
        {classroomId === undefined && <div id="practice" className="scroll-mt-16">
          <Section
            title={t('student.available.topics')}
            emptyText={needle ? t('student.available.noMatch') : t('student.available.noTopics')}
            items={topics}
            startingKey={startingKey}
            onStart={start}
            layout="list"
          />
        </div>}
      </div>
    )

  return (
    <div className="flex flex-col gap-6">
      {classroomId === undefined ? (
        <PageHeader title={t('student.available.title')} description={t('student.available.subtitle')} />
      ) : (
        <>
          <PageHeader title={t('student.available.activities')} description={classroom?.classroom_name} />
          <VeduteButton asChild variant="quiet" className="self-start">
            <Link to="/">{t('student.classrooms.back')}</Link>
          </VeduteButton>
        </>
      )}
      {(classroom || classroomId === undefined) && <>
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
      </>}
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
  /** 標題層級：獨立區塊為 h2，教室分組巢狀在「教室活動」內為 h3 */
  level?: 2 | 3
  children: ReactNode
}

/** 有標題的區塊。 */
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

/** 教室活動用兩欄卡片（標題、狀態、說明、主按鈕）；個人練習是單欄卡片（標題、題庫、次按鈕）。 */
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

/** 教室活動卡片：標題、整體進度與完成狀態，下面每題一列，各自開始、繼續或查看總結（F-29.6、S-04.7）。 */
function ActivityCard({ activity, startingKey, onStart }: ActivityCardProps) {
  const t = useT()
  const navigate = useNavigate()
  const inClassroom = useMatch('/classrooms/:classroomId/activities') !== null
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
                  to={`/topics/${encodeURIComponent(topic.topic_id)}?activity=${encodeURIComponent(activity.id)}${inClassroom ? '&from=classroom' : ''}`}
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

/** 每題只有一場對話：沒開始才能開始；已有對話只能繼續（進行中）或查看總結（已結束），不能重開。 */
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
