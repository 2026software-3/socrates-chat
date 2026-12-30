import { useMemo } from 'react'
import { Link } from 'react-router'
import { ArrowRight } from 'lucide-react'
import { Button } from '@/components/vedute/button'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { HorizontalBreakdownChart, type BreakdownBarItem } from '@/features/admin/admin-charts'
import { AdminCard, AdminStatusBadge } from '@/features/admin/admin-ui'
import { CLASS_LABEL, FUNCTION_LABEL, KIND_LABEL, type DiagnosticEvent } from '@/features/admin/diagnostics-model'
import { RequestChart } from '@/features/admin/request-chart'
import type { HealthTimeseriesView } from '@/features/admin/service-health-model'
import { useI18n, useT } from '@/i18n'

export function OverviewCharts({ data, since }: { data: HealthTimeseriesView; since: string }) {
  const t = useT()
  const failures = useMemo<BreakdownBarItem[]>(
    () =>
      data.diagnostic_breakdown
        .map((item) => ({
          key: `${item.kind}-${item.failure_class}`,
          label: t(CLASS_LABEL[item.failure_class] ?? 'admin.overview.unavailable'),
          sublabel: t(KIND_LABEL[item.kind]),
          count: item.count,
          tone: 'caeruleum' as const,
          to: `/admin/diagnostics?${new URLSearchParams({ from: since, kind: item.kind, failure_class: item.failure_class }).toString()}`,
        }))
        .sort((a, b) => b.count - a.count),
    [data, t, since],
  )

  return (
    <div className="grid items-start gap-4 lg:grid-cols-5">
      <AdminCard className="min-w-0 space-y-3 p-5 lg:col-span-3">
        <div className="flex flex-wrap items-center justify-between gap-x-3">
          <h2 className="type-h3 text-ink">{t('admin.charts.requestTrendTitle')}</h2>
          <Button asChild variant="link" className="-mr-4">
            <Link to="/admin/metrics">{t('admin.health.metricsLink')}</Link>
          </Button>
        </div>
        {data.requests_available ? (
          <RequestChart points={data.requests} bucket={data.bucket} range={data.period_days} />
        ) : (
          <p className="type-note text-ink-soft">{t('admin.health.statsUnavailable')}</p>
        )}
      </AdminCard>
      <AdminCard className="min-w-0 space-y-3 p-5 lg:col-span-2">
        <h2 className="type-h3 flex min-h-11 items-center text-ink">{t('admin.charts.breakdownTitle')}</h2>
        {data.diagnostics_available ? (
          <HorizontalBreakdownChart items={failures} emptyLabel={t('admin.charts.noFailureData')} />
        ) : (
          <p className="type-note text-ink-soft">{t('admin.overview.unavailable')}</p>
        )}
      </AdminCard>
    </div>
  )
}

export function OverviewChartsSkeleton() {
  const t = useT()
  return (
    <SkeletonRegion loadingLabel={t('common.loading')} className="grid gap-4 lg:grid-cols-5">
      {['lg:col-span-3', 'lg:col-span-2'].map((span) => (
        <div key={span} className={`space-y-4 rounded-sm border border-ink-faint bg-surface p-5 ${span}`}>
          <Skeleton className="h-6 w-36" />
          <Skeleton className="h-64 w-full" />
        </div>
      ))}
    </SkeletonRegion>
  )
}

export function RecentErrors({ errors }: { errors: DiagnosticEvent[] }) {
  const t = useT()
  const { lang } = useI18n()
  const date = useMemo(
    () => new Intl.DateTimeFormat(lang, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }),
    [lang],
  )
  return (
    <AdminCard className="overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 px-5 py-2">
        <h2 className="type-h3 text-ink">{t('admin.overview.recent')}</h2>
        <Button asChild variant="link" className="-mr-4">
          <Link to="/admin/diagnostics">{t('admin.overview.viewAll')}</Link>
        </Button>
      </div>
      {errors.length === 0 ? (
        <p className="type-body px-5 pb-4 text-ink-soft">{t('admin.overview.recentEmpty')}</p>
      ) : (
        <ul>
          {errors.map((e, i) => {
            const functionLabel = FUNCTION_LABEL[e.function]
            return (
              <li key={`${e.request_id}-${i}`} className="border-t border-ink-faint">
                <Link
                  to={`/admin/diagnostics?request_id=${encodeURIComponent(e.request_id)}`}
                  className="flex min-h-13 items-center gap-3 px-5 py-2.5 text-ink no-underline hover:bg-paper-lit focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-chalk"
                >
                  <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1">
                    <time dateTime={e.occurred_at} className="type-note text-ink-soft tabular-nums">
                      {date.format(new Date(e.occurred_at))}
                    </time>
                    <span className="type-body-strong">{t(KIND_LABEL[e.kind])}</span>
                    <AdminStatusBadge tone={e.failure_class === 'invalid_output' ? 'draft' : 'error'}>
                      {t(CLASS_LABEL[e.failure_class])}
                    </AdminStatusBadge>
                    <span className="type-body text-ink-soft">{functionLabel ? t(functionLabel) : e.function}</span>
                    <span className="type-note text-ink-soft sm:ml-auto">
                      {t('admin.overview.request', { id: e.request_id.slice(0, 8) })}
                    </span>
                  </span>
                  <ArrowRight className="size-4 shrink-0 text-chalk" strokeWidth={1.5} aria-hidden="true" />
                </Link>
              </li>
            )
          })}
        </ul>
      )}
    </AdminCard>
  )
}
