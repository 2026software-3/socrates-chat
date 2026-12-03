import { useEffect, useMemo, useState, type FormEvent } from 'react'
import { Link, useSearchParams } from 'react-router'
import { ChevronDown, Clock, Search, X } from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { Meta } from '@/components/vedute/meta'
import { AdminCard, AdminEmptyState, AdminErrorAlert, AdminSectionSkeleton, AdminStatusBadge } from '@/features/admin/admin-ui'
import {
  TRACE_FILTERS_EMPTY,
  TRACE_STATUSES,
  formatMs,
  traceFiltersFromParams,
  traceFiltersToParams,
  type TraceFilters,
  type TraceSummary,
} from '@/features/admin/trace-model'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useI18n, useT } from '@/i18n'
import type { Page as PageResult } from '@/lib/types'
import { usePagedFetch } from '@/lib/use-fetch'

const PAGE_SIZE = 50

export function TracesPage() {
  const t = useT()
  const { lang } = useI18n()
  const isDesktop = useMediaQuery('(min-width: 1024px)', true)
  const [params, setParams] = useSearchParams()
  const applied = useMemo(() => traceFiltersFromParams(params), [params])
  const [draft, setDraft] = useState<TraceFilters>(applied)
  const date = useMemo(
    () => new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'medium' }),
    [lang],
  )

  useEffect(() => setDraft(applied), [applied])

  const query = traceFiltersToParams(applied)
  query.set('limit', String(PAGE_SIZE))
  const list = usePagedFetch<TraceSummary, PageResult<TraceSummary>>(`/api/admin/traces?${query.toString()}`)

  const apply = (next: TraceFilters) => setParams(traceFiltersToParams(next))
  const submit = (e: FormEvent) => {
    e.preventDefault()
    apply({ ...draft, route: draft.route.trim() })
  }
  const filtered = Object.values(applied).some(Boolean)

  return (
    <div className="space-y-6">
      <PageHeader title={t('admin.trace.title')} description={t('admin.trace.intro')} />

      <p className="type-note border-l border-caeruleum py-1 pl-3 text-ink-soft">{t('admin.trace.retention')}</p>

      <nav aria-label={t('admin.diag.related')} className="flex flex-wrap gap-2">
        <Button asChild variant="quiet">
          <Link to="/admin/diagnostics">{t('admin.nav.diagnostics')}</Link>
        </Button>
        <Button asChild variant="quiet">
          <Link to="/admin/diagnostics/fingerprints">{t('admin.fp.link')}</Link>
        </Button>
        <Button asChild variant="quiet">
          <Link to="/admin/metrics">{t('admin.nav.metrics')}</Link>
        </Button>
      </nav>

      <AdminCard className="p-5">
        <form onSubmit={submit} className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4" noValidate>
          <Field
            id="trace-route"
            label={t('admin.trace.route')}
            value={draft.route}
            autoComplete="off"
            spellCheck={false}
            placeholder="/api/conversations/{id}/messages"
            onChange={(e) => setDraft({ ...draft, route: e.target.value })}
          />
          <div className="grid gap-1">
            <label htmlFor="trace-status" className="type-note text-ink-soft">
              {t('admin.trace.status')}
            </label>
            <div className="relative">
              <select
                id="trace-status"
                className="vedute-input appearance-none pr-8"
                value={draft.status}
                onChange={(e) => setDraft({ ...draft, status: e.target.value as TraceFilters['status'] })}
              >
                <option value="">{t('admin.diag.any')}</option>
                {TRACE_STATUSES.map((s) => (
                  <option key={s} value={s}>
                    {t(s === 'ok' ? 'admin.trace.status.ok' : 'admin.trace.status.error')}
                  </option>
                ))}
              </select>
              <ChevronDown
                className="pointer-events-none absolute right-0 top-1/2 size-4 -translate-y-1/2 text-ink-soft"
                strokeWidth={1.5}
                aria-hidden="true"
              />
            </div>
          </div>
          <Field
            id="trace-min"
            label={t('admin.trace.minDuration')}
            type="number"
            min={0}
            inputMode="numeric"
            value={draft.min_duration_ms}
            onChange={(e) => setDraft({ ...draft, min_duration_ms: e.target.value.replace(/\D/g, '') })}
          />
          <div className="flex flex-wrap items-end gap-2">
            <Button type="submit" variant="primary">
              <Search className="size-4" strokeWidth={1.5} aria-hidden="true" />
              {t('admin.diag.apply')}
            </Button>
            <Button
              type="button"
              variant="quiet"
              onClick={() => {
                setDraft(TRACE_FILTERS_EMPTY)
                apply(TRACE_FILTERS_EMPTY)
              }}
            >
              <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
              {t('admin.diag.reset')}
            </Button>
          </div>
        </form>
      </AdminCard>

      {list.loading && !list.items ? <AdminSectionSkeleton rows={3} /> : null}
      {list.error ? <AdminErrorAlert error={list.error} onRetry={list.reload} /> : null}
      {list.items?.length === 0 ? (
        <AdminEmptyState>{filtered ? t('admin.trace.emptyFiltered') : t('admin.trace.empty')}</AdminEmptyState>
      ) : null}

      {list.items?.length ? (
        isDesktop ? (
          <div className="overflow-hidden rounded-sm border border-ink-faint bg-surface">
            <table aria-label={t('admin.trace.table')} className="w-full border-collapse text-left">
              <thead>
                <tr className="border-b border-ink-faint bg-paper-deep">
                  <th scope="col" className="type-body-strong px-5 py-3 text-ink">
                    {t('admin.diag.time')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.trace.route')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.diag.status')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-right text-ink">
                    {t('admin.trace.duration')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-right text-ink">
                    {t('admin.trace.spans')}
                  </th>
                  <th scope="col" className="px-4 py-3">
                    <span className="sr-only">{t('admin.trace.open')}</span>
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y divide-ink-faint">
                {list.items.map((trace) => (
                  <tr key={trace.trace_id} className="align-middle">
                    <td className="type-body whitespace-nowrap px-5 py-3 text-ink">
                      <time dateTime={trace.started_at}>{date.format(new Date(trace.started_at))}</time>
                    </td>
                    <td className="type-body break-all px-4 py-3 text-ink">{trace.route}</td>
                    <td className="px-4 py-3">
                      <AdminStatusBadge tone={trace.status === 'error' ? 'error' : 'active'}>
                        {String(trace.http_status)}
                      </AdminStatusBadge>
                    </td>
                    <td className="type-body-strong px-4 py-3 text-right text-ink tabular-nums">
                      {formatMs(trace.duration_ms)}
                    </td>
                    <td className="type-body px-4 py-3 text-right text-ink-soft tabular-nums">
                      {trace.span_count}
                      {trace.truncated ? ` · ${t('admin.trace.truncated')}` : ''}
                    </td>
                    <td className="px-4 py-3 text-right">
                      <Button asChild variant="quiet">
                        <Link to={`/admin/traces/${trace.trace_id}`}>{t('admin.trace.open')}</Link>
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <ul aria-label={t('admin.trace.table')} className="space-y-3">
            {list.items.map((trace) => (
              <li key={trace.trace_id}>
                <AdminCard className="space-y-3 p-4">
                  <div className="flex flex-wrap items-start justify-between gap-2">
                    <h2 className="type-h3 break-all text-ink">{trace.route}</h2>
                    <AdminStatusBadge tone={trace.status === 'error' ? 'error' : 'active'}>
                      {String(trace.http_status)}
                    </AdminStatusBadge>
                  </div>
                  <div className="grid gap-1.5">
                    <Meta
                      icon={Clock}
                      label={t('admin.diag.time')}
                      value={<time dateTime={trace.started_at}>{date.format(new Date(trace.started_at))}</time>}
                    />
                    <Meta
                      icon={Clock}
                      label={t('admin.trace.duration')}
                      value={<span className="tabular-nums">{formatMs(trace.duration_ms)}</span>}
                    />
                    <Meta
                      icon={Clock}
                      label={t('admin.trace.spans')}
                      value={
                        <span className="tabular-nums">
                          {trace.span_count}
                          {trace.truncated ? ` · ${t('admin.trace.truncated')}` : ''}
                        </span>
                      }
                    />
                  </div>
                  <div className="border-t border-ink-faint pt-2">
                    <Button asChild variant="quiet" className="w-full">
                      <Link to={`/admin/traces/${trace.trace_id}`}>{t('admin.trace.open')}</Link>
                    </Button>
                  </div>
                </AdminCard>
              </li>
            ))}
          </ul>
        )
      ) : null}

      {list.moreError ? (
        <AdminErrorAlert error={list.moreError} onRetry={list.loadMore} />
      ) : list.hasMore ? (
        <div>
          <Button type="button" variant="quiet" disabled={list.loadingMore} onClick={list.loadMore}>
            {list.loadingMore ? t('common.loadingMore') : t('common.loadMore')}
          </Button>
        </div>
      ) : null}
    </div>
  )
}
