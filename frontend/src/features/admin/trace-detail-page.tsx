import { useMemo } from 'react'
import { Link, useParams } from 'react-router'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { AdminCard, AdminEmptyState, AdminErrorAlert, AdminSectionSkeleton, AdminStatusBadge } from '@/features/admin/admin-ui'
import {
  formatMs,
  isTraceId,
  layoutSpans,
  type SpanRow,
  type TraceDetail,
} from '@/features/admin/trace-model'
import { useT } from '@/i18n'
import { useFetch } from '@/lib/use-fetch'

export function TraceDetailPage() {
  const t = useT()
  const { traceId = '' } = useParams<{ traceId: string }>()
  const valid = isTraceId(traceId)
  const detail = useFetch<TraceDetail>(valid ? `/api/admin/traces/${traceId}` : null)
  const rows = useMemo(() => layoutSpans(detail.data?.spans ?? []), [detail.data])
  const root = rows.find((r) => r.span.kind === 'request')?.span
  const total = rows.reduce((max, r) => Math.max(max, r.offsetMs + r.span.duration_ms), 0)
  const truncated = rows.some((r) => r.span.truncated)
  const notFound = !valid || detail.error?.status === 404

  return (
    <div className="space-y-6">
      <PageHeader title={t('admin.trace.detailTitle')} description={traceId} />

      <nav aria-label={t('admin.diag.related')} className="flex flex-wrap gap-2">
        <Button asChild variant="quiet">
          <Link to="/admin/traces">{t('admin.trace.back')}</Link>
        </Button>
        {valid ? (
          <Button asChild variant="quiet">
            <Link to={`/admin/diagnostics?trace_id=${traceId}`}>{t('admin.trace.relatedEvents')}</Link>
          </Button>
        ) : null}
      </nav>

      {valid && detail.loading && !detail.data ? <AdminSectionSkeleton rows={3} /> : null}
      {notFound ? <AdminEmptyState>{t('admin.trace.notFound')}</AdminEmptyState> : null}
      {valid && detail.error && detail.error.status !== 404 ? (
        <AdminErrorAlert error={detail.error} onRetry={detail.reload} />
      ) : null}

      {root ? (
        <AdminCard className="space-y-2 p-5">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="type-h3 break-all text-ink">{root.name}</h2>
            {root.http_status !== null ? (
              <AdminStatusBadge tone={root.status === 'error' ? 'error' : 'active'}>
                {String(root.http_status)}
              </AdminStatusBadge>
            ) : null}
          </div>
          <p className="type-note text-ink-soft tabular-nums">
            {t('admin.trace.summary', { duration: formatMs(root.duration_ms), count: rows.length })}
          </p>
        </AdminCard>
      ) : null}

      {truncated ? <Alert kind="info">{t('admin.trace.truncatedNote')}</Alert> : null}

      {rows.length ? (
        <section aria-labelledby="trace-waterfall" className="space-y-3">
          <h2 id="trace-waterfall" className="type-h3 text-ink">
            {t('admin.trace.waterfall')}
          </h2>
          <p className="type-note flex justify-between text-ink-soft tabular-nums" aria-hidden="true">
            <span>0</span>
            <span>{formatMs(total)}</span>
          </p>
          <ol aria-label={t('admin.trace.waterfall')} className="divide-y divide-ink-faint rounded-sm border border-ink-faint bg-surface">
            {rows.map((row) => (
              <SpanItem key={row.span.span_id} row={row} />
            ))}
          </ol>
          <p className="type-note text-ink-soft">{t('admin.trace.legend')}</p>
        </section>
      ) : null}
    </div>
  )
}

function barClass(row: SpanRow): string {
  if (row.span.status === 'error') return 'fill-error'
  return row.span.kind === 'request' ? 'fill-caeruleum' : 'fill-aerugo'
}

function SpanItem({ row }: { row: SpanRow }) {
  const t = useT()
  const { span } = row
  const detail = [span.component, span.operation, span.failure_class].filter(Boolean).join(' · ')
  const description = t('admin.trace.barLabel', {
    start: formatMs(Math.round(row.offsetMs)),
    duration: formatMs(span.duration_ms),
  })
  return (
    <li className="space-y-1.5 px-4 py-3" style={{ paddingLeft: `${1 + row.depth * 1.25}rem` }}>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <span className="flex min-w-0 flex-wrap items-center gap-1.5">
          <span className="type-body-strong break-all text-ink">{span.name}</span>
          {span.status === 'error' ? (
            <AdminStatusBadge tone="error">{t('admin.trace.status.error')}</AdminStatusBadge>
          ) : null}
          {row.parallel ? <AdminStatusBadge tone="inactive">{t('admin.trace.parallel')}</AdminStatusBadge> : null}
          {span.truncated ? <AdminStatusBadge tone="draft">{t('admin.trace.truncated')}</AdminStatusBadge> : null}
        </span>
        <span className="type-note text-ink tabular-nums">{formatMs(span.duration_ms)}</span>
      </div>
      {detail ? <p className="type-note break-all text-ink-soft">{detail}</p> : null}
      <svg className="h-3 w-full" role="img" aria-label={description} focusable="false">
        <rect x="0" y="4" width="100%" height="4" className="fill-paper-deep" />
        <rect
          x={`${row.offsetPct.toFixed(2)}%`}
          y="0"
          width={`${row.widthPct.toFixed(2)}%`}
          height="12"
          rx="1"
          className={barClass(row)}
        />
      </svg>
    </li>
  )
}
