import { ArrowRight, CircleCheck, LockKeyhole, MessageCircle, Users } from 'lucide-react'
import { useEffect, useMemo } from 'react'
import { ActivityBooksButton } from '@/features/books/book-list'
import { Link, useLocation, useMatch, useNavigate, useParams, useSearchParams } from 'react-router'
import { useAccountLanguage } from '@/auth/auth-context'
import { EmptyBlock, ErrorBlock, LoadingBlock, Page } from '@/components/page'
import { LoadMore } from '@/components/load-more'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Alert as VeduteAlert } from '@/components/vedute/alert'
import { Button as VeduteButton } from '@/components/vedute/button'
import { DirectoryRow, DirectoryRowSkeleton } from '@/components/vedute/directory-row'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import { StackBar, type StackBarSegment } from '@/components/vedute/stack-bar'
import { Stamp } from '@/components/vedute/stamp'
import { Meta } from '@/components/vedute/meta'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { useClassroomsBase } from '@/features/classrooms/use-base'
import { ClaimGroups } from '@/features/dashboard/claim-groups'
import { ActivitiesPanel } from '@/features/teacher/activities-page'
import { ClassroomRoster } from '@/features/teacher/roster-page'
import { SummaryCard } from '@/features/teacher/summaries-page'
import { errorText, useI18n, useT } from '@/i18n'
import { isApiError } from '@/lib/api'
import type { Activity, Classroom, ClassDashboard, Page as PageResult, TeacherSummary, Topic, TopicDistribution } from '@/lib/types'
import { useFetch, usePagedFetch } from '@/lib/use-fetch'

function DistributionFeedback({ loading, error, onRetry }: { loading: boolean; error: unknown; onRetry: () => void }) {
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
  return loading ? (
    <SkeletonRegion loadingLabel={t('common.loading')}>
      <DirectoryRowSkeleton variant="topic" />
    </SkeletonRegion>
  ) : null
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

/** 單一教室：人數摘要、前往學生名單，以及該教室的討論活動（建立、管理，點活動看論點分布）。 */
export function ClassroomPage() {
  return <WithClassroom>{(classroom) => <ClassroomBody key={classroom.id} classroom={classroom} />}</WithClassroom>
}

function ClassroomBody({ classroom }: { classroom: Classroom }) {
  const t = useT()
  const base = useClassroomsBase()
  const navigate = useNavigate()
  const [search] = useSearchParams()
  const isAdmin = base.startsWith('/admin')
  const detail = `${base}/${classroom.id}`
  const studentsRoute = useMatch(`${base}/:classroomId/students`)
  const tab = studentsRoute ? 'students' : search.get('tab') === 'distribution' ? 'distribution' : 'activities'
  const stats = useFetch<ClassDashboard>(`/api/dashboard/class?classroom_id=${encodeURIComponent(classroom.id)}`)
  const crumbs = [{ label: t('classrooms.nav'), to: base }]
  if (studentsRoute) crumbs.push({ label: classroom.name, to: detail })

  function selectTab(value: string) {
    if (value === tab) return
    if (value === 'students') void navigate(`${detail}/students`)
    else if (value === 'distribution') void navigate(`${detail}?tab=distribution`)
    else if (value === 'activities') void navigate(detail)
  }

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
          {stats.data ? (
            <div className="flex min-w-0 flex-wrap gap-x-4 gap-y-2">
              <Meta icon={Users} label={t('dashboard.class.students')} value={stats.data.students_total} />
              <Meta icon={MessageCircle} label={t('dashboard.class.participating')} value={stats.data.students_participating} />
              <Meta icon={CircleCheck} label={t('dashboard.completed')} value={stats.data.completed} />
            </div>
          ) : null}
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
            <TabsTrigger value="distribution">{t('classrooms.distribution')}</TabsTrigger>
            <TabsTrigger value="students">{t('classrooms.students')}</TabsTrigger>
          </TabsList>
          <TabsContent value="activities">
            <ActivitiesPanel classroomId={classroom.id} detailBase={`${detail}/activities`} />
          </TabsContent>
          <TabsContent value="distribution">
            <DistributionPanel stats={stats} detail={detail} />
          </TabsContent>
          <TabsContent value="students">
            <ClassroomRoster classroom={classroom} classroomDetail />
          </TabsContent>
        </Tabs>
      </div>
    </Page>
  )
}

/**
 * Figma E11：論點分布頁籤。每個活動底下逐題一張卡：題號版號、完成場數、主張比例長條與圖例，
 * 「查看主張與理由」連到該活動頁的那一題（E12）。只顯示人數與比例，不列個別學生。
 */
function DistributionPanel({ stats, detail }: { stats: ReturnType<typeof useFetch<ClassDashboard>>; detail: string }) {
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
      <DistributionFeedback loading={stats.loading && !data} error={stats.error} onRetry={stats.reload} />
      {data?.masked ? <VeduteAlert>{t('dashboard.class.masked')}</VeduteAlert> : null}
      {data && !data.masked && data.activities.length === 0 ? <EmptyBlock>{t('dashboard.class.empty')}</EmptyBlock> : null}
      {data && !data.masked && data.activities.length > 0 ? (
        <>
          <p className="type-note text-ink-soft">{t('classrooms.distributionNote')}</p>
          {data.activities.map((activity) => (
            <section key={activity.activity_id} aria-labelledby={`distribution-${activity.activity_id}`} className="space-y-3">
              <h3 id={`distribution-${activity.activity_id}`} className="type-h3 wrap-anywhere text-ink">
                <Link
                  to={`${detail}/activities/${encodeURIComponent(activity.activity_id)}`}
                  className="-my-2 inline-flex min-h-11 max-w-full items-center underline decoration-chalk decoration-1 underline-offset-4 focus-visible:outline-2 -outline-offset-2 focus-visible:outline-chalk"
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
        </>
      ) : null}
    </div>
  )
}

function TopicDistributionCard({ topic, numeral, title, href }: { topic: TopicDistribution; numeral: number; title: string; href: string }) {
  const t = useT()
  const segments: StackBarSegment[] = topic.claims.map((group) => ({
    label: group.other ? t('dashboard.claims.other') : (group.name ?? ''),
    value: group.count,
  }))
  if (topic.ungrouped > 0) segments.push({ label: t('classrooms.ungroupedSegment'), value: topic.ungrouped, tone: 'neutral' })
  return (
    <article className="flex h-full flex-col gap-3 border border-ink bg-surface px-4 pt-3.5 pb-4">
      <div className="flex items-center gap-3">
        <Stamp prefix="QVAEST." numeral={numeral} tone="caeruleum" size="sm" />
        <div className="min-w-0 flex-1 space-y-1">
          <h4 className="type-h3 wrap-anywhere text-ink">{title}</h4>
          <Meta variant="bibliographic" icon={Users} value={t('classrooms.topicCompleted', { count: topic.completed })} />
        </div>
      </div>
      {segments.length > 0 ? (
        <StackBar ariaLabel={t('dashboard.claims')} segments={segments} className="min-w-0" />
      ) : (
        <p className="type-note text-ink-soft">{t('dashboard.claims.empty')}</p>
      )}
      <VeduteButton asChild variant="quiet" className="mt-auto w-full sm:w-auto sm:self-start focus-visible:outline-solid">
        <Link to={href} aria-label={t('classrooms.viewClaimsOf', { title })}>
          <ArrowRight aria-hidden="true" />
          {t('classrooms.viewClaims')}
        </Link>
      </VeduteButton>
    </article>
  )
}

/** 單一活動：論點分布，以及每位學生的總結（可點進學生）。 */
export function ClassroomActivityPage() {
  const { activityId } = useParams()
  const accountLanguage = useAccountLanguage()
  if (!accountLanguage) return <LoadingBlock />
  return <WithClassroom>{(classroom) => <ActivityBody key={accountLanguage} classroom={classroom} activityId={activityId ?? ''} />}</WithClassroom>
}

function ActivityBody({ classroom, activityId }: { classroom: Classroom; activityId: string }) {
  const t = useT()
  const base = useClassroomsBase()
  const { lang } = useI18n()
  const room = encodeURIComponent(classroom.id)
  // 活動可能已封存，所以兩種都查；一個教室的活動數不多，一次取 200 筆
  const active = useFetch<PageResult<Activity>>(`/api/activities?classroom_id=${room}&limit=200`)
  const archived = useFetch<PageResult<Activity>>(`/api/activities?classroom_id=${room}&limit=200&archived=true`)
  const topics = useFetch<Topic[]>('/api/topics')
  // 題名翻譯只是顯示用；載入中或失敗時退回儀表板給的原文標題
  const topicTitles = useMemo(
    () => new Map((topics.data ?? []).map((item) => [item.id, item.translations?.[lang]?.title])),
    [topics.data, lang],
  )
  const dashboard = useFetch<ClassDashboard>(`/api/dashboard/class?classroom_id=${room}`)
  const summaries = usePagedFetch<TeacherSummary>(
    `/api/summaries?classroom_id=${room}&activity=${encodeURIComponent(activityId)}&language=${lang}`,
  )
  const activity = [...(active.data?.items ?? []), ...(archived.data?.items ?? [])].find((a) => a.id === activityId)
  const distribution = dashboard.data?.activities.find((a) => a.activity_id === activityId)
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
                    meta={<Meta variant="bibliographic" icon={CircleCheck} value={t('dashboard.class.activityCompleted', { count: topic.completed })} />}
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
        <h2 className="text-lg font-medium">{t('classrooms.studentSummaries')}</h2>
        <Alert>
          <AlertDescription>{t('teacher.summaries.privacyNote')}</AlertDescription>
        </Alert>
        {summaries.loading && !summaries.items ? <LoadingBlock /> : null}
        {summaries.error ? <ErrorBlock error={summaries.error} onRetry={summaries.reload} /> : null}
        {summaries.items && summaries.items.length === 0 ? <EmptyBlock>{t('teacher.summaries.empty')}</EmptyBlock> : null}
        {summaries.items && summaries.items.length > 0 ? (
          <ul className="space-y-3">
            {summaries.items.map((r) => (
              <SummaryCard key={r.conversation_id} row={r} />
            ))}
          </ul>
        ) : null}
        <LoadMore hasMore={summaries.hasMore} loading={summaries.loadingMore} error={summaries.moreError} onLoadMore={summaries.loadMore} />
      </section>
    </Page>
  )
}

/** 單一學生在這間教室的討論情形：他完成的每場對話總結（不含原文）。 */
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
          <Button asChild variant="outline">
            <Link to={`/admin/diagnostics?user_id=${encodeURIComponent(studentId)}`}>
              {t('admin.diag.viewRelated')}
            </Link>
          </Button>
        ) : undefined
      }
      crumbs={[
        { label: t('classrooms.nav'), to: base },
        { label: classroom.name, to: `${base}/${classroom.id}` },
        { label: t('classrooms.students'), to: `${base}/${classroom.id}/students` },
        { label: name },
      ]}
    >
      <Alert>
        <AlertDescription>{t('teacher.summaries.privacyNote')}</AlertDescription>
      </Alert>
      {summaries.loading && !summaries.items ? <LoadingBlock /> : null}
      {summaries.error ? <ErrorBlock error={summaries.error} onRetry={summaries.reload} /> : null}
      {summaries.items && summaries.items.length === 0 ? <EmptyBlock>{t('classrooms.studentEmpty')}</EmptyBlock> : null}
      {summaries.items && summaries.items.length > 0 ? (
        <ul className="space-y-3">
          {summaries.items.map((r) => (
            <SummaryCard key={r.conversation_id} row={r} linkStudent={false} />
          ))}
        </ul>
      ) : null}
      <LoadMore hasMore={summaries.hasMore} loading={summaries.loadingMore} error={summaries.moreError} onLoadMore={summaries.loadMore} />
    </Page>
  )
}
