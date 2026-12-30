import { ArrowRight, CircleCheck, LockKeyhole, MessageCircle, UserCheck, UserMinus, Users, type LucideIcon } from 'lucide-react'
import { useEffect, useMemo } from 'react'
import { ActivityBooksButton } from '@/features/books/book-list'
import { Link, useLocation, useMatch, useNavigate, useParams, useSearchParams } from 'react-router'
import { useAccountLanguage } from '@/auth/auth-context'
import { EmptyBlock, ErrorBlock, LoadingBlock, Page } from '@/components/page'
import { LoadMore } from '@/components/load-more'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { InfoHint } from '@/components/vedute/info-hint'
import { Button as VeduteButton } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { StackBar, StackBarSkeleton } from '@/components/vedute/stack-bar'
import { Stamp } from '@/components/vedute/stamp'
import { Meta } from '@/components/vedute/meta'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { useClassroomsBase } from '@/features/classrooms/use-base'
import { ClaimGroups } from '@/features/dashboard/claim-groups'
import { claimSegments } from '@/lib/claim-segments'
import { ActivitiesPanel } from '@/features/teacher/activities-page'
import { ClassroomRoster } from '@/features/teacher/roster-page'
import { SummaryCard, SummaryFeedback } from '@/features/teacher/summaries-page'
import { errorText, useI18n, useT } from '@/i18n'
import { isApiError } from '@/lib/api'
import type { Activity, Classroom, ClassroomDetail, ClassDashboard, Page as PageResult, TeacherSummary, Topic, TopicDistribution, TopicParticipation } from '@/lib/types'
import { useFetch, usePagedFetch } from '@/lib/use-fetch'

function DistributionFeedback({
  loading,
  error,
  onRetry,
  adminView = false,
}: {
  loading: boolean
  error: unknown
  onRetry: () => void
  adminView?: boolean
}) {
  const t = useT()
  if (error) {
    return (
      <VeduteAlert kind="error">
        <p>{errorText(t, error)}</p>
        {isApiError(error) && error.requestId ? <p>{t('common.requestId', { id: error.requestId })}</p> : null}
        <VeduteButton variant="quiet" className="mt-2" onClick={onRetry}>{t('common.retry')}</VeduteButton>
      </VeduteAlert>
    )
  }
  if (!loading) return null
  if (adminView) {
    return (
      <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-4">
        <div className="space-y-3">
          {Array.from({ length: 2 }, (_, i) => (
            <div key={i} className="space-y-2.5 border border-ink-faint bg-surface p-4">
              <Skeleton className="h-5 w-48" />
              <StackBarSkeleton size="sm" showLegend={false} />
            </div>
          ))}
        </div>
      </SkeletonRegion>
    )
  }
  return (
    <SkeletonRegion loadingLabel={t('common.loading')}>
      <DirectoryRowSkeleton variant="topic" />
    </SkeletonRegion>
  )
}

function ParticipationStatCard({
  icon: Icon,
  label,
  value,
}: {
  icon: LucideIcon
  label: string
  value: number
}) {
  return (
    <div
      data-vedute-stat-card=""
      className="flex items-center gap-3 border border-ink-faint bg-surface px-4 py-3.5"
    >
      <span className="inline-flex size-9 shrink-0 items-center justify-center border border-ink-faint bg-paper text-ink">
        <Icon className="size-4" strokeWidth={1.5} aria-hidden="true" />
      </span>
      <div className="min-w-0">
        <p className="type-note text-ink-soft">{label}</p>
        <p className="type-h2 tabular-nums text-ink">{value}</p>
      </div>
    </div>
  )
}

/** 依網址的教室 id 找教室；載入中、失敗與找不到都在這裡處理，找到才渲染 `children`。 */
function WithClassroom({ children }: { children: (classroom: Classroom) => React.ReactNode }) {
  const t = useT()
  const base = useClassroomsBase()
  const { classroomId } = useParams()
  const classrooms = useFetch<Classroom[]>('/api/classrooms')
  const classroom = classrooms.data?.find((c) => c.id === classroomId)
  if (classrooms.error) return <ErrorBlock error={classrooms.error} onRetry={classrooms.reload} />
  if (!classrooms.data) return <LoadingBlock />
  if (!classroom) {
    return (
      <Page title={t('error.not_found')}>
        <Link to={base} className="underline">
          {t('classrooms.backToList')}
        </Link>
      </Page>
    )
  }
  return <>{children(classroom)}</>
}

export function ClassroomPage() {
  const { classroomId = '' } = useParams()
  return <ClassroomBody key={classroomId} classroomId={classroomId} />
}

function ClassroomBody({ classroomId }: { classroomId: string }) {
  const t = useT()
  const base = useClassroomsBase()
  const room = useFetch<ClassroomDetail>(`/api/classrooms/${encodeURIComponent(classroomId)}`)
  if (room.error?.status === 404) {
    return (
      <Page title={t('error.not_found')}>
        <Link to={base} className="underline">{t('classrooms.backToList')}</Link>
      </Page>
    )
  }
  if (!room.data) {
    return room.error ? <ErrorBlock error={room.error} onRetry={room.reload} /> : <LoadingBlock />
  }
  return <ClassroomContent classroom={room.data} room={room} />
}

function ClassroomContent({ classroom, room }: {
  classroom: ClassroomDetail
  room: ReturnType<typeof useFetch<ClassroomDetail>>
}) {
  const t = useT()
  const base = useClassroomsBase()
  const navigate = useNavigate()
  const [search] = useSearchParams()
  const isAdmin = base.startsWith('/admin')
  const detail = `${base}/${classroom.id}`
  const studentsRoute = useMatch(`${base}/:classroomId/students`)
  const stats = useFetch<ClassDashboard>(`/api/dashboard/class?classroom_id=${encodeURIComponent(classroom.id)}`)
  const wantsDistribution = search.get('tab') === 'distribution'
  const tab = studentsRoute ? 'students' : wantsDistribution ? 'distribution' : 'activities'
  const crumbs = [{ label: t('classrooms.nav'), to: base }]
  if (studentsRoute) crumbs.push({ label: classroom.name, to: detail })

  function selectTab(value: string) {
    if (value === tab) return
    if (value === 'students') void navigate(`${detail}/students`)
    else if (value === 'distribution') void navigate(`${detail}?tab=distribution`)
    else if (value === 'activities') void navigate(detail)
  }

  const counts = [
    { icon: Users, label: t('dashboard.class.classroomStudentsTotal'), value: classroom.student_count },
    { icon: UserCheck, label: t('classrooms.joined'), value: classroom.joined_count },
    { icon: UserMinus, label: t('classrooms.neverLoggedIn'), value: classroom.never_logged_in_count },
  ]

  return (
    <Page
      title={classroom.name}
      crumbs={[...crumbs, { label: studentsRoute ? t('classrooms.students') : classroom.name }]}
      description={[classroom.year_label, classroom.description].filter(Boolean).join(' · ') || undefined}
    >
      <div className="max-w-5xl space-y-4">
        {classroom.is_archived ? (
          <VeduteAlert>
            <div className="flex items-start gap-2">
              <LockKeyhole aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
              <div className="min-w-0 space-y-1">
                <p className="type-body-strong">{t('classrooms.archived')}</p>
                <p>{t('classrooms.archivedRosterHint')}</p>
              </div>
            </div>
          </VeduteAlert>
        ) : null}
        <div className="flex flex-wrap items-center justify-between gap-3">
          {room.loading ? (
            <SkeletonRegion loadingLabel={t('common.loading')} className="flex-1">
              <Skeleton className="h-10 w-full" />
            </SkeletonRegion>
          ) : room.error ? (
            <ErrorBlock error={room.error} onRetry={room.reload} />
          ) : isAdmin ? (
            <div className="grid flex-1 basis-full gap-3 sm:basis-0 sm:grid-cols-2">
              {counts.map((count) => <ParticipationStatCard key={count.label} {...count} />)}
              {stats.data ? (
                <ParticipationStatCard icon={CircleCheck} label={t('dashboard.class.participating')} value={stats.data.students_participating} />
              ) : stats.loading ? <Skeleton className="h-20 w-full" /> : null}
            </div>
          ) : (
            <div className="flex min-w-0 flex-wrap gap-x-4 gap-y-2">
              {counts.map((count) => <Meta key={count.label} {...count} />)}
              {stats.data ? <Meta icon={MessageCircle} label={t('dashboard.class.participating')} value={stats.data.students_participating} /> : null}
              {stats.data && !stats.data.masked ? <Meta icon={CircleCheck} label={t('dashboard.completed')} value={stats.data.completed} /> : null}
            </div>
          )}
          {isAdmin ? (
            <VeduteButton asChild variant="quiet" className="ml-auto">
              <Link to={`/admin/diagnostics?classroom_id=${encodeURIComponent(classroom.id)}`}>
                {t('admin.diag.viewRelated')}
              </Link>
            </VeduteButton>
          ) : (
            <VeduteButton asChild variant="quiet" className="ml-auto">
              <Link to={`${detail}/ai`}>{t('aiSettings.link')}</Link>
            </VeduteButton>
          )}
        </div>
        <Tabs value={tab} onValueChange={selectTab} activationMode="manual">
          <TabsList aria-label={classroom.name}>
            <TabsTrigger value="activities">{t('classrooms.activity')}</TabsTrigger>
            <TabsTrigger value="distribution">
              {isAdmin ? t('classrooms.participation') : t('classrooms.distribution')}
            </TabsTrigger>
            <TabsTrigger value="students">{t('classrooms.students')}</TabsTrigger>
          </TabsList>
          <TabsContent value="activities">
            <ActivitiesPanel classroomId={classroom.id} detailBase={`${detail}/activities`} />
          </TabsContent>
          <TabsContent value="distribution">
            <DistributionPanel stats={stats} detail={detail} isAdmin={isAdmin} />
          </TabsContent>
          <TabsContent value="students">
            <ClassroomRoster classroom={classroom} classroomDetail onMembershipChange={room.reload} />
          </TabsContent>
        </Tabs>
      </div>
    </Page>
  )
}

/**
 * 教師：論點分布頁籤。每個活動底下逐題一張卡：題號版號、完成人數、主張比例長條與圖例，「查看主張與理由」連到該活動頁的那一題。
 * 管理者：參與概況。每題參與人數左邊加龐貝藍比例長條（參與人數÷教室學生總數），手機放在題目下方；只顯示人數，不顯示主張或個別學生。
 */
function DistributionPanel({
  stats,
  detail,
  isAdmin,
}: {
  stats: ReturnType<typeof useFetch<ClassDashboard>>
  detail: string
  isAdmin: boolean
}) {
  const t = useT()
  const { lang } = useI18n()
  const topics = useFetch<Topic[]>('/api/topics')
  // 題名翻譯只是顯示用；載入中或失敗時退回儀表板給的原文標題
  const topicTitles = useMemo(
    () => new Map((topics.data ?? []).map((item) => [item.id, item.translations?.[lang]?.title])),
    [topics.data, lang],
  )
  const data = stats.data
  return (
    <div className="space-y-4">
      <DistributionFeedback loading={stats.loading && !data} error={stats.error} onRetry={stats.reload} adminView={isAdmin} />
      {data?.activities.length === 0 ? (
        <EmptyBlock>{t(data.masked ? 'classrooms.participationEmpty' : 'dashboard.class.empty')}</EmptyBlock>
      ) : null}
      {data?.masked
        ? data.activities.map((activity) => (
            <section key={activity.activity_id} aria-labelledby={`distribution-${activity.activity_id}`} className="space-y-3">
              <h3 id={`distribution-${activity.activity_id}`} className="type-h3 wrap-anywhere text-ink">
                {activity.title}
              </h3>
              <ul className="divide-y divide-ink-faint border border-ink-faint bg-surface">
                {activity.topics.map((topic, index) => (
                  <li key={topic.topic_id} className="min-w-0">
                    <AdminTopicParticipationRow
                      topic={topic}
                      numeral={index + 1}
                      title={topicTitles.get(topic.topic_id) ?? topic.title}
                      studentsTotal={data.students_total}
                    />
                  </li>
                ))}
              </ul>
            </section>
          ))
        : data?.activities.map((activity) => (
            <section key={activity.activity_id} aria-labelledby={`distribution-${activity.activity_id}`} className="space-y-3">
              <h3 id={`distribution-${activity.activity_id}`} className="type-h3 wrap-anywhere text-ink">
                <Link
                  to={`${detail}/activities/${encodeURIComponent(activity.activity_id)}`}
                  className="vedute-title-link"
                >
                  {activity.title}
                </Link>
              </h3>
              <ul className="grid gap-4 lg:grid-cols-2">
                {activity.topics.map((topic, index) => (
                  <li key={topic.topic_id} className="min-w-0">
                    <TopicDistributionCard
                      topic={topic}
                      numeral={index + 1}
                      title={topicTitles.get(topic.topic_id) ?? topic.title}
                      href={`${detail}/activities/${encodeURIComponent(activity.activity_id)}#topic-${topic.topic_id}`}
                    />
                  </li>
                ))}
              </ul>
            </section>
          ))}
    </div>
  )
}

function AdminTopicParticipationRow({
  topic,
  numeral,
  title,
  studentsTotal,
}: {
  topic: TopicParticipation
  numeral: number
  title: string
  studentsTotal: number
}) {
  const t = useT()
  const participating = Math.max(0, topic.students_participating)
  const remaining = Math.max(0, studentsTotal - participating)
  return (
    <div className="flex flex-col gap-3 px-4 py-3.5 md:flex-row md:items-center md:justify-between md:gap-6">
      <div className="flex min-w-0 items-center gap-3">
        <Stamp prefix="QVAEST." numeral={numeral} tone="caeruleum" />
        <h4 className="type-h3 min-w-0 wrap-anywhere text-ink">{title}</h4>
      </div>
      <div className="flex flex-col gap-2 md:w-72 md:shrink-0 md:flex-row md:items-center md:gap-3">
        <StackBar
          size="sm"
          showLegend={false}
          ariaLabel={t('classrooms.participationBarLabel', { title })}
          segments={[
            { label: t('dashboard.class.participating'), value: participating, tone: 'caeruleum' },
            { label: t('dashboard.class.students'), value: remaining, tone: 'track' },
          ]}
          className="min-w-0 md:flex-1"
        />
        <span className="type-note shrink-0 tabular-nums text-ink md:text-right">
          {t('classrooms.topicRatio', { count: participating, total: studentsTotal })}
        </span>
      </div>
    </div>
  )
}

function TopicDistributionCard({ topic, numeral, title, href }: { topic: TopicDistribution; numeral: number; title: string; href: string }) {
  const t = useT()
  const segments = claimSegments(t, topic)
  return (
    <article className="flex h-full flex-col gap-3 border border-ink bg-surface px-4 pt-3.5 pb-4">
      <div className="flex items-center gap-3 md:gap-4">
        <Stamp prefix="QVAEST." numeral={numeral} tone="caeruleum" />
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <h4 className="type-h3 wrap-anywhere text-ink">{title}</h4>
          <Meta variant="bibliographic" icon={Users} value={t('classrooms.topicCompleted', { count: topic.students_participating })} />
        </div>
      </div>
      {segments.length > 0 ? (
        <StackBar ariaLabel={t('dashboard.claims')} segments={segments} className="min-w-0" />
      ) : null}
      {topic.ungrouped > 0 ? (
        <p className="type-note text-ink-soft">{t('dashboard.claims.ungrouped', { count: topic.ungrouped })}</p>
      ) : segments.length === 0 ? (
        <p className="type-note text-ink-soft">{t('dashboard.claims.empty')}</p>
      ) : null}
      <VeduteButton asChild variant="quiet" className="mt-auto w-full sm:w-auto sm:self-start focus-visible:outline-solid">
        <Link to={href} aria-label={t('classrooms.viewClaimsOf', { title })}>
          <ArrowRight aria-hidden="true" />
          {t('classrooms.viewClaims')}
        </Link>
      </VeduteButton>
    </article>
  )
}

export function ClassroomActivityPage() {
  const { activityId } = useParams()
  const accountLanguage = useAccountLanguage()
  if (!accountLanguage) return <LoadingBlock />
  return <WithClassroom>{(classroom) => <ActivityBody key={accountLanguage} classroom={classroom} activityId={activityId ?? ''} />}</WithClassroom>
}

function ActivityBody({ classroom, activityId }: { classroom: Classroom; activityId: string }) {
  const t = useT()
  const base = useClassroomsBase()
  const isAdmin = base.startsWith('/admin')
  const { lang } = useI18n()
  const room = encodeURIComponent(classroom.id)
  const active = useFetch<PageResult<Activity>>(`/api/activities?classroom_id=${room}&limit=200`)
  const archived = useFetch<PageResult<Activity>>(`/api/activities?classroom_id=${room}&limit=200&archived=true`)
  const topics = useFetch<Topic[]>('/api/topics')
  const topicTitles = useMemo(
    () => new Map((topics.data ?? []).map((item) => [item.id, item.translations?.[lang]?.title])),
    [topics.data, lang],
  )
  const dashboard = useFetch<ClassDashboard>(`/api/dashboard/class?classroom_id=${room}`)
  const summaries = usePagedFetch<TeacherSummary>(
    `/api/summaries?classroom_id=${room}&activity=${encodeURIComponent(activityId)}&language=${lang}`,
  )
  const activity = [...(active.data?.items ?? []), ...(archived.data?.items ?? [])].find((a) => a.id === activityId)
  const distribution = dashboard.data?.masked === false ? dashboard.data.activities.find((a) => a.activity_id === activityId) : undefined
  const topicOrder = activity?.topic_ids ?? []
  const summaryGroups = groupByTopic(summaries.items ?? [], topicOrder)
  // 從論點分布頁籤的「查看主張與理由」進來時帶 #topic-<id>：資料到了再捲到那一題
  const { hash } = useLocation()
  useEffect(() => {
    if (hash && distribution) document.getElementById(decodeURIComponent(hash.slice(1)))?.scrollIntoView?.()
  }, [hash, distribution])
  const loadingMeta = (active.loading || archived.loading) && !activity
  const title = activity?.translations?.[lang]?.title ?? activity?.title ?? t('classrooms.activity')
  const description = activity?.translations?.[lang]?.description ?? activity?.description

  return (
    <Page
      title={title}
      crumbs={[
        { label: t('classrooms.nav'), to: base },
        { label: classroom.name, to: `${base}/${classroom.id}` },
        { label: title },
      ]}
      description={description || undefined}
    >
      {loadingMeta ? <LoadingBlock /> : null}
      {!loadingMeta && !activity && !active.error && !archived.error ? <EmptyBlock>{t('error.not_found')}</EmptyBlock> : null}
      {active.error ? <ErrorBlock error={active.error} onRetry={active.reload} /> : null}
      {activity ? <ActivityBooksButton activity={activity} classroomArchived={classroom.is_archived} /> : null}

      <section className="space-y-3">
        <h2 className="type-h2 text-ink">{t('classrooms.distribution')}</h2>
        <DistributionFeedback loading={dashboard.loading && !dashboard.data} error={dashboard.error} onRetry={dashboard.reload} />
        {dashboard.data?.masked ? (
          <VeduteAlert>{t('dashboard.class.masked')}</VeduteAlert>
        ) : dashboard.data ? (
          distribution ? (
            <div className="space-y-6">
              {distribution.topics.map((topic, index) => (
                <section key={topic.topic_id} id={`topic-${topic.topic_id}`} className="scroll-mt-24 space-y-3">
                  <DirectoryRow
                    variant="topic"
                    stamp={<Stamp prefix="QVAEST." numeral={index + 1} tone="caeruleum" />}
                    title={<h3 className="wrap-anywhere">{topicTitles.get(topic.topic_id) ?? topic.title}</h3>}
                    meta={<Meta variant="bibliographic" icon={Users} value={t('classrooms.topicCompleted', { count: topic.students_participating })} />}
                  />
                  <ClaimGroups topic={topic} activityTitle={title} activityId={distribution.activity_id} onChanged={dashboard.reload} canRegroup={!classroom.is_archived} />
                </section>
              ))}
            </div>
          ) : (
            <EmptyBlock>{t('dashboard.class.empty')}</EmptyBlock>
          )
        ) : null}
      </section>

      <section className="space-y-3">
        <div className="flex items-center gap-2">
          <h2 className="type-h2 text-ink">{t('classrooms.studentSummaries')}</h2>
          <InfoHint kind="ai" label={t('common.hint.about', { topic: t('classrooms.studentSummaries') })}>
            {t(isAdmin ? 'teacher.summaries.aiNote' : 'teacher.summaries.privacyNote')}
          </InfoHint>
        </div>
        {summaries.loading && !summaries.items ? <LoadingBlock /> : null}
        {summaries.error ? <ErrorBlock error={summaries.error} onRetry={summaries.reload} /> : null}
        {summaries.items && summaries.items.length === 0 ? <EmptyBlock>{t('teacher.summaries.empty')}</EmptyBlock> : null}
        {summaries.items && summaries.items.length > 0 ? (
          topicOrder.length > 1 || summaryGroups.length > 1 ? (
            <div className="space-y-6">
              {summaryGroups.map(({ id, title: topicTitle, rows }) => {
                const heading = topicTitles.get(id) ?? topicTitle
                return (
                  <section key={id} aria-label={t('classrooms.studentSummariesOf', { title: heading })} className="space-y-3">
                    <h3 className="type-h3 border-b border-ink pb-2 wrap-anywhere text-ink">{heading}</h3>
                    <SummaryList rows={rows} showTopic={false} />
                  </section>
                )
              })}
            </div>
          ) : <SummaryList rows={summaries.items} />
        ) : null}
        <LoadMore hasMore={summaries.hasMore} loading={summaries.loadingMore} error={summaries.moreError} onLoadMore={summaries.loadMore} />
      </section>
    </Page>
  )
}

function SummaryList({ rows, showTopic }: { rows: TeacherSummary[]; showTopic?: boolean }) {
  return (
    <ul className="space-y-3">
      {rows.map((row) => <SummaryCard key={row.conversation_id} row={row} showTopic={showTopic} />)}
    </ul>
  )
}

/** 同一題的總結放在一起，依活動的題目順序；已刪除的題目排最後（S-04.7）。 */
function groupByTopic(rows: TeacherSummary[], topicOrder: string[]) {
  const groups = new Map<string, { id: string; title: string; rows: TeacherSummary[] }>()
  for (const row of rows) {
    const id = row.topic_id ?? row.title
    const group = groups.get(id)
    if (group) group.rows.push(row)
    else groups.set(id, { id, title: row.title, rows: [row] })
  }
  const rank = (id: string) => {
    const index = topicOrder.indexOf(id)
    return index < 0 ? topicOrder.length : index
  }
  return [...groups.values()].sort((a, b) => rank(a.id) - rank(b.id))
}

export function ClassroomStudentPage() {
  const { studentId } = useParams()
  const accountLanguage = useAccountLanguage()
  if (!accountLanguage) return <LoadingBlock />
  return <WithClassroom>{(classroom) => <StudentBody key={accountLanguage} classroom={classroom} studentId={studentId ?? ''} />}</WithClassroom>
}

function StudentBody({ classroom, studentId }: { classroom: Classroom; studentId: string }) {
  const t = useT()
  const base = useClassroomsBase()
  const isAdmin = base.startsWith('/admin')
  const { lang } = useI18n()
  // 從學生總結列表進來時帶著列表的篩選與頁數，返回時交還
  const { state } = useLocation()
  const summaries = usePagedFetch<TeacherSummary>(
    `/api/summaries?classroom_id=${encodeURIComponent(classroom.id)}&student=${encodeURIComponent(studentId)}&language=${lang}`,
  )
  const first = summaries.items?.[0]
  const name = first ? (first.student_name ?? first.student_email) : t('classrooms.student')
  return (
    <Page
      title={name}
      description={first?.student_name ? first.student_email : undefined}
      actions={
        isAdmin ? (
          <VeduteButton asChild variant="quiet">
            <Link to={`/admin/diagnostics?user_id=${encodeURIComponent(studentId)}`}>
              {t('admin.diag.viewRelated')}
            </Link>
          </VeduteButton>
        ) : (
          <VeduteButton asChild variant="quiet">
            <Link to="/teacher/summaries" state={state}>{t('teacher.summaries.back')}</Link>
          </VeduteButton>
        )
      }
      crumbs={[
        { label: t('classrooms.nav'), to: base },
        { label: classroom.name, to: `${base}/${classroom.id}` },
        { label: t('classrooms.students'), to: `${base}/${classroom.id}/students` },
        { label: name },
      ]}
    >
      <p className="type-body wrap-anywhere text-ink-soft">
        {classroom.name}{first?.student_number && <> · {first.student_number}</>}
      </p>
      <SummaryFeedback
        loading={summaries.loading && !summaries.items}
        error={summaries.error}
        onRetry={summaries.reload}
        empty={summaries.items?.length === 0 ? t('classrooms.studentEmpty') : undefined}
      />
      {summaries.items && summaries.items.length > 0 ? (
        <section aria-labelledby="student-learning" className="space-y-3">
          <div className="flex items-center gap-2">
            <h2 id="student-learning" className="type-h2 text-ink">{t('teacher.summaries.learning')}</h2>
            <InfoHint kind="ai" label={t('common.hint.about', { topic: t('teacher.summaries.learning') })}>
              {t(isAdmin ? 'teacher.summaries.aiNote' : 'teacher.summaries.privacyNote')}
            </InfoHint>
          </div>
          <ul className="space-y-3">
            {summaries.items.map((r) => (
              <SummaryCard key={r.conversation_id} row={r} linkStudent={false} />
            ))}
          </ul>
        </section>
      ) : null}
      <SummaryFeedback loading={summaries.loadingMore} error={summaries.moreError} onRetry={summaries.loadMore} />
      {summaries.hasMore && !summaries.moreError && (
        <VeduteButton variant="quiet" disabled={summaries.loadingMore} onClick={summaries.loadMore}>
          {t('common.loadMore')}
        </VeduteButton>
      )}
    </Page>
  )
}
