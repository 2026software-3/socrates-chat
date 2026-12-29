import { useState } from 'react'
import { Link } from 'react-router'
import { ArrowRight } from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { AdminErrorAlert, AdminSectionSkeleton, AutoRefreshControl, PeriodSelector } from '@/features/admin/admin-ui'
import type { Period, SystemStatus } from '@/features/admin/diagnostics-model'
import { PERIOD_DAYS, type HealthTimeseriesView, type HealthView } from '@/features/admin/service-health-model'
import { SystemDetails } from '@/features/admin/system-details'
import { OverviewCharts, OverviewChartsSkeleton, RecentErrors } from '@/features/admin/system-overview'
import { SystemStatusCard } from '@/features/admin/system-status'
import { useT, type MessageKey } from '@/i18n'
import type { Classroom, EmailList, Topic } from '@/lib/types'
import { useFetch, type FetchState } from '@/lib/use-fetch'

type Area = {
  numeral: string
  to: string
  title: MessageKey
  metric: MessageKey
  /** 沒有數字的區域只寫範圍 */
  count?: { value: number | undefined; loading: boolean }
}

const counted = <T,>(state: FetchState<T>, count: (data: T) => number | undefined) => ({
  value: state.data === undefined ? undefined : count(state.data),
  loading: state.data === undefined && state.error === undefined,
})

export function AdminHome() {
  const t = useT()
  const [period, setPeriod] = useState<Period>('24h')
  const days = PERIOD_DAYS[period]
  const status = useFetch<SystemStatus>(`/api/admin/status?period=${period}`)
  const health = useFetch<HealthView>(`/api/admin/health?period_days=${days}`)
  const timeseries = useFetch<HealthTimeseriesView>(`/api/admin/health/timeseries?period_days=${days}`)
  // 目前數字的讀取時間：期間的起點與「清理多久沒成功」都以它為準
  const [asOf, setAsOf] = useState(() => Date.now())
  const since = new Date(asOf - days * 86_400_000).toISOString()

  const sources = [health, status, timeseries]
  const error = sources.find((source) => source.error !== undefined)?.error
  const settled = [health, status].every((source) => source.data !== undefined || source.error !== undefined)
  const reload = () => {
    setAsOf(Date.now())
    sources.forEach((source) => source.reload())
  }
  const changePeriod = (next: Period) => {
    setAsOf(Date.now())
    setPeriod(next)
  }

  return (
    <div className="space-y-6">
      <PageHeader title={t('admin.home.title')} />

      <section aria-labelledby="overview-heading" className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 id="overview-heading" className="type-h2 text-ink">
            {t('admin.overview.title')}
          </h2>
          <div className="flex flex-wrap items-center gap-3">
            <PeriodSelector value={period} onChange={changePeriod} />
            <AutoRefreshControl loading={sources.some((source) => source.loading)} onRefresh={reload} />
          </div>
        </div>
        {error !== undefined ? <AdminErrorAlert error={error} onRetry={reload} /> : null}
        {settled ? (
          <SystemStatusCard health={health.data} status={status.data} since={since} now={asOf} />
        ) : (
          <AdminSectionSkeleton rows={3} />
        )}
      </section>

      <AreaNav />

      {timeseries.data ? (
        <OverviewCharts data={timeseries.data} since={since} />
      ) : timeseries.error === undefined ? (
        <OverviewChartsSkeleton />
      ) : null}
      {status.data?.diagnostics_available ? <RecentErrors errors={status.data.recent_errors} /> : null}
      {health.data ? <SystemDetails health={health.data} /> : null}
    </div>
  )
}

function AreaNav() {
  const t = useT()
  const classrooms = useFetch<Classroom[]>('/api/classrooms')
  const teachers = useFetch<EmailList>('/api/admin/teachers')
  const books = useFetch<unknown[]>('/api/book-works')
  const topics = useFetch<Topic[]>('/api/topics')
  const systemAi = useFetch<{ keys?: unknown[] }>('/api/admin/system-ai')

  const areas: Area[] = [
    {
      numeral: 'Β', to: '/admin/classrooms', title: 'admin.home.classrooms', metric: 'admin.home.classroomsMetric',
      count: counted(classrooms, (data) => data.length),
    },
    {
      numeral: 'Γ', to: '/admin/teachers', title: 'admin.home.teachers', metric: 'admin.home.teachersMetric',
      count: counted(teachers, (data) => data.emails.length),
    },
    {
      numeral: 'Δ', to: '/admin/books', title: 'admin.home.books', metric: 'admin.home.booksMetric',
      count: counted(books, (data) => data.length),
    },
    {
      numeral: 'Ε', to: '/admin/topics', title: 'admin.home.topics', metric: 'admin.home.topicsMetric',
      count: counted(topics, (data) => data.filter((topic) => topic.is_active).length),
    },
    {
      numeral: 'ΣΤ', to: '/admin/system-ai', title: 'admin.home.settings', metric: 'admin.home.settingsMetric',
      count: counted(systemAi, (data) => data.keys?.length),
    },
    { numeral: 'Ζ', to: '/admin/diagnostics', title: 'admin.home.logs', metric: 'admin.home.logsScope' },
  ]

  return (
    <nav aria-label={t('admin.home.areasHeading')}>
      <ul className="grid auto-rows-fr rounded-sm border border-ink sm:grid-cols-2 sm:gap-3 sm:border-0 lg:grid-cols-3">
        {areas.map((area) => (
          <li key={area.to} className="not-first:border-t not-first:border-ink-faint sm:not-first:border-t-0">
            <Link
              to={area.to}
              className="flex h-full min-h-14 items-center gap-3 rounded-sm bg-surface px-4 py-1.5 text-ink no-underline hover:bg-paper-lit focus-visible:outline-2 focus-visible:-outline-offset-2 sm:border sm:border-ink sm:py-2.5 focus-visible:outline-chalk"
            >
              <span aria-hidden="true" className="type-greek-label inline-flex size-9 shrink-0 items-center justify-center border border-ink-faint bg-paper text-ink">
                {area.numeral}
              </span>
              <span className="min-w-0 flex-1">
                <span className="type-body-strong block">{t(area.title)}</span>{' '}
                <span className="type-note flex items-center gap-1.5 text-ink-soft">
                  <span>{t(area.metric)}</span>{' '}
                  {area.count?.loading ? (
                    <SkeletonRegion loadingLabel={t('common.loading')}>
                      <Skeleton className="h-4 w-8" />
                    </SkeletonRegion>
                  ) : area.count ? (
                    <span className="type-body-strong text-ink tabular-nums">{area.count.value ?? '–'}</span>
                  ) : null}
                </span>
              </span>
              <ArrowRight className="size-4 shrink-0 text-chalk" strokeWidth={1.5} aria-hidden="true" />
            </Link>
          </li>
        ))}
      </ul>
    </nav>
  )
}
