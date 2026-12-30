import { useEffect, useMemo, useState, type FormEvent } from 'react'
import { Link, useSearchParams } from 'react-router'
import { ChevronDown, ChevronRight, Clock, FileDiff, Search, User, X } from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Button } from '@/components/vedute/button'
import { Expand } from '@/components/vedute/expand'
import { Field } from '@/components/vedute/field'
import { Meta } from '@/components/vedute/meta'
import {
  AdminCard,
  AdminEmptyState,
  AdminErrorAlert,
  AdminSectionSkeleton,
  AdminStatusBadge,
  AutoRefreshControl,
  CopyIdButton,
} from '@/features/admin/admin-ui'
import { isoToLocal, isUuid, localToIso } from '@/features/admin/diagnostics-model'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useI18n, useT } from '@/i18n'
import type { Page as PageResult } from '@/lib/types'
import { usePagedFetch } from '@/lib/use-fetch'

const PAGE_SIZE = 50

export type AuditLogItem = {
  id: string
  created_at: string
  actor_id: string | null
  actor_email: string | null
  actor_name: string | null
  action: string
  target: string
  reason: string | null
  item_count: number | null
  old_value: unknown | null
  new_value: unknown | null
}

type AuditFilters = {
  from: string
  to: string
  action: string
  actor_id: string
  target: string
}

const EMPTY_AUDIT_FILTERS: AuditFilters = {
  from: '',
  to: '',
  action: '',
  actor_id: '',
  target: '',
}

function filtersFromParams(params: URLSearchParams): AuditFilters {
  return {
    from: params.get('from') ?? '',
    to: params.get('to') ?? '',
    action: params.get('action') ?? '',
    actor_id: params.get('actor_id') ?? '',
    target: params.get('target') ?? '',
  }
}

function filtersToParams(filters: AuditFilters): URLSearchParams {
  const params = new URLSearchParams()
  if (filters.from) params.set('from', filters.from)
  if (filters.to) params.set('to', filters.to)
  if (filters.action) params.set('action', filters.action)
  if (filters.actor_id) params.set('actor_id', filters.actor_id)
  if (filters.target) params.set('target', filters.target)
  return params
}

function toDraft(applied: AuditFilters): AuditFilters {
  return {
    ...applied,
    from: applied.from ? isoToLocal(applied.from) : '',
    to: applied.to ? isoToLocal(applied.to) : '',
  }
}

function formatActor(item: AuditLogItem, fallback: string): string {
  if (item.actor_name && item.actor_email) return `${item.actor_name} (${item.actor_email})`
  return item.actor_name ?? item.actor_email ?? item.actor_id ?? fallback
}

export function AuditLogsPage() {
  const t = useT()
  const { lang } = useI18n()
  const isDesktop = useMediaQuery('(min-width: 1024px)', true)
  const [params, setParams] = useSearchParams()
  const applied = useMemo(() => filtersFromParams(params), [params])
  const [draft, setDraft] = useState<AuditFilters>(() => toDraft(applied))
  const [formError, setFormError] = useState<'range' | 'actorId'>()
  const [expandedIds, setExpandedIds] = useState<Set<string>>(() => new Set())

  const date = useMemo(
    () => new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'medium' }),
    [lang],
  )
  const number = useMemo(() => new Intl.NumberFormat(lang), [lang])

  useEffect(() => {
    setDraft(toDraft(applied))
    setFormError(undefined)
  }, [applied])

  const query = filtersToParams(applied)
  query.set('limit', String(PAGE_SIZE))
  const list = usePagedFetch<AuditLogItem, PageResult<AuditLogItem>>(`/api/admin/audit-logs?${query.toString()}`)

  const apply = (next: AuditFilters) => setParams(filtersToParams(next))

  const submit = (e: FormEvent) => {
    e.preventDefault()
    const actorId = draft.actor_id.trim()
    if (actorId && !isUuid(actorId)) {
      setFormError('actorId')
      return
    }
    const fromIso = draft.from ? localToIso(draft.from) : ''
    const toIso = draft.to ? localToIso(draft.to) : ''
    if (fromIso && toIso && new Date(fromIso) >= new Date(toIso)) {
      setFormError('range')
      return
    }
    setFormError(undefined)
    apply({
      from: fromIso ?? '',
      to: toIso ?? '',
      action: draft.action.trim(),
      actor_id: actorId,
      target: draft.target.trim(),
    })
  }

  // 多數動作直接顯示代碼；代碼同時放在 title，篩選時照代碼輸入
  const actionLabel = (action: string) =>
    action === 'database_accessed' ? t('admin.audit.action.database_accessed') : action

  const toggleExpand = (id: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const filtered = Object.values(applied).some(Boolean)

  return (
    <div className="space-y-6">
      <PageHeader
        title={t('admin.audit.title')}
        hint={t('admin.audit.intro')}
        actions={<AutoRefreshControl loading={list.loading} onRefresh={list.reload} />}
      />

      <AdminCard className="p-5">
        <form onSubmit={submit} className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3" noValidate>
          <Field
            id="audit-from"
            label={t('admin.diag.from')}
            type="datetime-local"
            value={draft.from}
            aria-invalid={formError === 'range' || undefined}
            onChange={(e) => setDraft({ ...draft, from: e.target.value })}
          />
          <Field
            id="audit-to"
            label={t('admin.diag.to')}
            type="datetime-local"
            value={draft.to}
            aria-invalid={formError === 'range' || undefined}
            onChange={(e) => setDraft({ ...draft, to: e.target.value })}
          />
          <Field
            id="audit-action"
            label={t('admin.audit.action')}
            value={draft.action}
            autoComplete="off"
            spellCheck={false}
            placeholder="system_ai.update"
            onChange={(e) => setDraft({ ...draft, action: e.target.value })}
          />
          <Field
            id="audit-actor"
            label={t('admin.audit.actorId')}
            value={draft.actor_id}
            autoComplete="off"
            spellCheck={false}
            aria-invalid={formError === 'actorId' || undefined}
            onChange={(e) => setDraft({ ...draft, actor_id: e.target.value })}
          />
          <Field
            id="audit-target"
            label={t('admin.audit.target')}
            value={draft.target}
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => setDraft({ ...draft, target: e.target.value })}
          />
          {formError === 'range' ? (
            <p role="alert" className="type-note text-error sm:col-span-2 lg:col-span-3">
              {t('admin.diag.invalidRange')}
            </p>
          ) : formError === 'actorId' ? (
            <p role="alert" className="type-note text-error sm:col-span-2 lg:col-span-3">
              {t('admin.audit.invalidActorId')}
            </p>
          ) : null}
          <div className="flex flex-wrap items-end gap-2 sm:col-span-2 lg:col-span-3">
            <Button type="submit" variant="primary">
              <Search className="size-4" strokeWidth={1.5} aria-hidden="true" />
              {t('admin.diag.apply')}
            </Button>
            <Button
              type="button"
              variant="quiet"
              onClick={() => {
                setFormError(undefined)
                setDraft(EMPTY_AUDIT_FILTERS)
                apply(EMPTY_AUDIT_FILTERS)
              }}
            >
              <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
              {t('admin.diag.reset')}
            </Button>
          </div>
        </form>
      </AdminCard>

      {list.loading && !list.items ? <AdminSectionSkeleton rows={4} /> : null}
      {list.error ? <AdminErrorAlert error={list.error} onRetry={list.reload} /> : null}
      {list.items?.length === 0 ? (
        <AdminEmptyState>{filtered ? t('admin.audit.emptyFiltered') : t('admin.audit.empty')}</AdminEmptyState>
      ) : null}

      {list.items?.length ? (
        isDesktop ? (
          <div className="overflow-hidden rounded-sm border border-ink-faint bg-surface">
            <table aria-label={t('admin.audit.table')} className="w-full border-collapse text-left">
              <thead>
                <tr className="border-b border-ink-faint bg-paper-deep">
                  <th scope="col" className="type-body-strong px-5 py-3 text-ink">
                    {t('admin.diag.time')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.audit.action')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.audit.actor')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.audit.target')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.audit.summaryCol')}
                  </th>
                  <th scope="col" className="px-4 py-3">
                    <span className="sr-only">{t('admin.diag.details')}</span>
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y divide-ink-faint">
                {list.items.map((item) => {
                  const hasDiff = item.old_value !== null || item.new_value !== null
                  const open = expandedIds.has(item.id)
                  return (
                    <tr key={item.id} className="align-top">
                      <td className="type-body whitespace-nowrap px-5 py-3 text-ink">
                        <time dateTime={item.created_at}>{date.format(new Date(item.created_at))}</time>
                      </td>
                      <td className="px-4 py-3">
                        <span className="inline-flex" title={item.action}>
                          <AdminStatusBadge tone="inactive">{actionLabel(item.action)}</AdminStatusBadge>
                        </span>
                      </td>
                      <td className="type-body break-all px-4 py-3 text-ink">
                        <div>{formatActor(item, t('admin.audit.systemActor'))}</div>
                        {item.actor_id ? (
                          <div className="mt-1 flex items-center gap-1">
                            <Link
                              to={`/admin/diagnostics?user_id=${encodeURIComponent(item.actor_id)}`}
                              className="type-note text-chalk underline"
                            >
                              {t('admin.diag.sameAccount')}
                            </Link>
                            <CopyIdButton value={item.actor_id} label={t('admin.copy.actorId')} />
                          </div>
                        ) : null}
                      </td>
                      <td className="type-body break-all px-4 py-3 text-ink">{item.target}</td>
                      <td className="type-note break-words px-4 py-3 text-ink-soft">
                        {item.reason ? <p>{item.reason}</p> : null}
                        {item.item_count !== null ? (
                          <p>{t('admin.audit.itemCount', { count: number.format(item.item_count) })}</p>
                        ) : null}
                        {open && hasDiff ? <AuditDiff item={item} /> : null}
                      </td>
                      <td className="px-4 py-3 text-right">
                        {hasDiff ? (
                          <Button
                            type="button"
                            variant="ghost"
                            aria-expanded={open}
                            onClick={() => toggleExpand(item.id)}
                          >
                            {open ? (
                              <ChevronDown className="size-4" strokeWidth={1.5} aria-hidden="true" />
                            ) : (
                              <ChevronRight className="size-4" strokeWidth={1.5} aria-hidden="true" />
                            )}
                            {open ? t('admin.diag.collapse') : t('admin.audit.diff')}
                          </Button>
                        ) : null}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <ul aria-label={t('admin.audit.table')} className="space-y-3">
            {list.items.map((item) => {
              const hasDiff = item.old_value !== null || item.new_value !== null
              const open = expandedIds.has(item.id)
              return (
                <li key={item.id}>
                  <AdminCard className="space-y-3 p-4">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="inline-flex" title={item.action}>
                        <AdminStatusBadge tone="inactive">{actionLabel(item.action)}</AdminStatusBadge>
                      </span>
                      <time dateTime={item.created_at} className="type-note text-ink-soft">
                        {date.format(new Date(item.created_at))}
                      </time>
                    </div>
                    <div className="grid gap-1.5">
                      <Meta
                        icon={User}
                        label={t('admin.audit.actor')}
                        value={
                          <span className="break-all">
                            {formatActor(item, t('admin.audit.systemActor'))}
                          </span>
                        }
                      />
                      <Meta
                        icon={FileDiff}
                        label={t('admin.audit.target')}
                        value={<span className="break-all">{item.target}</span>}
                      />
                      {item.reason ? (
                        <Meta icon={Clock} label={t('admin.audit.reason')} value={item.reason} />
                      ) : null}
                      {item.item_count !== null ? (
                        <Meta
                          icon={Clock}
                          label={t('admin.audit.summaryCol')}
                          value={t('admin.audit.itemCount', { count: number.format(item.item_count) })}
                        />
                      ) : null}
                    </div>
                    {hasDiff ? <Expand open={open}><AuditDiff item={item} /></Expand> : null}
                    <div className="flex flex-wrap items-center gap-2 border-t border-ink-faint pt-2">
                      {hasDiff ? (
                        <Button
                          type="button"
                          variant="quiet"
                          aria-expanded={open}
                          onClick={() => toggleExpand(item.id)}
                        >
                          {open ? t('admin.diag.collapse') : t('admin.audit.diff')}
                        </Button>
                      ) : null}
                      {item.actor_id ? (
                        <Button asChild variant="quiet">
                          <Link to={`/admin/diagnostics?user_id=${encodeURIComponent(item.actor_id)}`}>
                            {t('admin.diag.sameAccount')}
                          </Link>
                        </Button>
                      ) : null}
                    </div>
                  </AdminCard>
                </li>
              )
            })}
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

function AuditDiff({ item }: { item: AuditLogItem }) {
  const t = useT()
  return (
    <div className="mt-2 grid gap-2 sm:grid-cols-2">
      {item.old_value !== null ? (
        <div className="rounded-sm border border-ink-faint bg-paper/50 p-2.5">
          <p className="type-note mb-1 text-ink-soft">{t('admin.audit.oldValue')}</p>
          <pre className="type-note font-serif max-h-48 overflow-auto whitespace-pre-wrap break-all text-ink">
            {JSON.stringify(item.old_value, null, 2)}
          </pre>
        </div>
      ) : null}
      {item.new_value !== null ? (
        <div className="rounded-sm border border-ink-faint bg-paper/50 p-2.5">
          <p className="type-note mb-1 text-ink-soft">{t('admin.audit.newValue')}</p>
          <pre className="type-note font-serif max-h-48 overflow-auto whitespace-pre-wrap break-all text-ink">
            {JSON.stringify(item.new_value, null, 2)}
          </pre>
        </div>
      ) : null}
    </div>
  )
}
