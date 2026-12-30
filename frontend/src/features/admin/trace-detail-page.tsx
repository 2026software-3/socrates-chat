import { useMemo, useState } from 'react'
import { Link, useParams } from 'react-router'
import { ChevronDown, ChevronRight, Clock, GitBranch, Route } from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Expand } from '@/components/vedute/expand'
import { Meta } from '@/components/vedute/meta'
import {
  AdminCard,
  AdminEmptyState,
  AdminErrorAlert,
  AdminSectionSkeleton,
  AdminStatusBadge,
  CopyIdButton,
} from '@/features/admin/admin-ui'
import {
  formatMs,
  isTraceId,
  layoutSpans,
  type SpanRow,
  type TraceDetail,
} from '@/features/admin/trace-model'
import { InfoHint } from '@/components/vedute/info-hint'
import { useI18n, useT } from '@/i18n'
import { useFetch } from '@/lib/use-fetch'

const RULER_TICKS = [0, 0.25, 0.5, 0.75, 1]

export function TraceDetailPage() {
  const t = useT()
  const { lang } = useI18n()
  const { traceId = '' } = useParams<{ traceId: string }>()
  const valid = isTraceId(traceId)
  const detail = useFetch<TraceDetail>(valid ? `/api/admin/traces/${traceId}` : null)
  const rows = useMemo(() => layoutSpans(detail.data?.spans ?? []), [detail.data])
  const root = rows.find((r) => r.span.kind === 'request')?.span
  const total = rows.reduce((max, r) => Math.max(max, r.offsetMs + r.span.duration_ms), 0)
  const truncated = rows.some((r) => r.span.truncated)
  const notFound = !valid || detail.error?.status === 404
  const dateFmt = useMemo(
    () => new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'medium' }),
    [lang],
  )

  return (
    <div className="space-y-6">
      <PageHeader
        title={t('admin.trace.detailTitle')}
        description={traceId}
        actions={valid ? <CopyIdButton value={traceId} label={t('admin.copy.traceId')} /> : undefined}
      />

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
        <AdminCard className="space-y-3 p-5">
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
          <div className="grid gap-1.5 sm:grid-cols-2">
            {root.route ? (
              <Meta
                icon={Route}
                label={t('admin.trace.route')}
                value={<span className="break-all">{root.route}</span>}
              />
            ) : null}
            <Meta
              icon={Clock}
              label={t('admin.trace.startedAt')}
              value={<time dateTime={root.started_at}>{dateFmt.format(new Date(root.started_at))}</time>}
            />
          </div>
        </AdminCard>
      ) : null}

      {truncated ? <Alert kind="info">{t('admin.trace.truncatedNote')}</Alert> : null}

      {rows.length ? (
        <section aria-labelledby="trace-waterfall" className="space-y-3">
          <div className="flex items-center gap-2">
            <h2 id="trace-waterfall" className="type-h3 text-ink">{t('admin.trace.waterfall')}</h2>
            <InfoHint label={t('common.hint.about', { topic: t('admin.trace.waterfall') })}>{t('admin.trace.legend')}</InfoHint>
          </div>
          <div className="rounded-sm border border-ink-faint bg-surface">
            <div
              aria-hidden="true"
              className="type-note grid grid-cols-5 border-b border-ink-faint bg-paper-deep px-4 py-2 text-ink-soft tabular-nums"
            >
              {RULER_TICKS.map((ratio, idx) => (
                <span
                  key={ratio}
                  className={
                    idx === 0
                      ? 'text-left'
                      : idx === RULER_TICKS.length - 1
                        ? 'text-right'
                        : 'text-center'
                  }
                >
                  {formatMs(Math.round(total * ratio))}
                </span>
              ))}
            </div>
            <ol aria-label={t('admin.trace.waterfall')} className="divide-y divide-ink-faint">
              {rows.map((row) => (
                <SpanItem key={row.span.span_id} row={row} />
              ))}
            </ol>
          </div>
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
  const [expanded, setExpanded] = useState(false)
  const detailParts = [span.component, span.operation, span.failure_class].filter(Boolean).join(' · ')
  const description = t('admin.trace.barLabel', {
    start: formatMs(Math.round(row.offsetMs)),
    duration: formatMs(span.duration_ms),
  })

  return (
    <li className="space-y-2 px-4 py-3">
      <div
        data-testid="span-header"
        style={{ paddingLeft: `${row.depth * 1.25}rem` }}
        className="space-y-1"
      >
        <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
          <span className="flex min-w-0 flex-wrap items-center gap-1.5">
            {row.depth > 0 ? (
              <GitBranch className="size-3.5 shrink-0 text-ink-soft" strokeWidth={1.5} aria-hidden="true" />
            ) : null}
            <span className="type-body-strong break-all text-ink">{span.name}</span>
            {span.status === 'error' ? (
              <AdminStatusBadge tone="error">{t('admin.trace.status.error')}</AdminStatusBadge>
            ) : null}
            {row.parallel ? <AdminStatusBadge tone="inactive">{t('admin.trace.parallel')}</AdminStatusBadge> : null}
            {span.truncated ? <AdminStatusBadge tone="draft">{t('admin.trace.truncated')}</AdminStatusBadge> : null}
          </span>
          <div className="flex items-center gap-2">
            <span className="type-note text-ink tabular-nums">{formatMs(span.duration_ms)}</span>
            <Button
              type="button"
              variant="ghost"
              aria-expanded={expanded}
              onClick={() => setExpanded((prev) => !prev)}
            >
              {expanded ? (
                <ChevronDown className="size-4" strokeWidth={1.5} aria-hidden="true" />
              ) : (
                <ChevronRight className="size-4" strokeWidth={1.5} aria-hidden="true" />
              )}
              {expanded ? t('admin.diag.collapse') : t('admin.diag.details')}
            </Button>
          </div>
        </div>
        {detailParts ? <p className="type-note break-all text-ink-soft">{detailParts}</p> : null}
      </div>

      <svg className="block h-3.5 w-full" role="img" aria-label={description} focusable="false">
        <line x1="25%" y1="0" x2="25%" y2="14" className="stroke-ink-faint" strokeDasharray="2 2" strokeWidth="1" />
        <line x1="50%" y1="0" x2="50%" y2="14" className="stroke-ink-faint" strokeDasharray="2 2" strokeWidth="1" />
        <line x1="75%" y1="0" x2="75%" y2="14" className="stroke-ink-faint" strokeDasharray="2 2" strokeWidth="1" />
        <rect x="0" y="5" width="100%" height="4" className="fill-paper-deep" />
        <rect
          x={`${row.offsetPct.toFixed(2)}%`}
          y="1"
          width={`${row.widthPct.toFixed(2)}%`}
          height="12"
          rx="1"
          className={barClass(row)}
        />
      </svg>

      <Expand open={expanded}>
        <dl className="type-note grid gap-x-4 gap-y-1 rounded-sm border border-ink-faint bg-paper/40 p-3 text-ink sm:grid-cols-2">
          <div>
            <dt className="text-ink-soft">{t('admin.trace.spanId')}</dt>
            <dd className="break-all tabular-nums">{span.span_id}</dd>
          </div>
          {span.parent_span_id ? (
            <div>
              <dt className="text-ink-soft">{t('admin.trace.parentSpanId')}</dt>
              <dd className="break-all tabular-nums">{span.parent_span_id}</dd>
            </div>
          ) : null}
          {span.target ? (
            <div>
              <dt className="text-ink-soft">{t('admin.fp.target')}</dt>
              <dd className="break-all">{span.target}</dd>
            </div>
          ) : null}
          {span.route ? (
            <div>
              <dt className="text-ink-soft">{t('admin.trace.route')}</dt>
              <dd className="break-all">{span.route}</dd>
            </div>
          ) : null}
          <div>
            <dt className="text-ink-soft">{t('admin.trace.offset')}</dt>
            <dd className="tabular-nums">{formatMs(Math.round(row.offsetMs))}</dd>
          </div>
          <div>
            <dt className="text-ink-soft">{t('admin.trace.duration')}</dt>
            <dd className="tabular-nums">{formatMs(span.duration_ms)}</dd>
          </div>
          {span.failure_class ? (
            <div>
              <dt className="text-ink-soft">{t('admin.diag.failureClass')}</dt>
              <dd>{span.failure_class}</dd>
            </div>
          ) : null}
        </dl>
      </Expand>
    </li>
  )
}
