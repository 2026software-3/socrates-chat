import { useMemo, useState, type FormEvent } from 'react'
import { Link, useSearchParams } from 'react-router'
import { AlertTriangle, CheckCircle2, Clock, Hash, Search, Workflow, X, type LucideIcon } from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Button } from '@/components/vedute/button'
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
  type AdminTone,
} from '@/features/admin/admin-ui'
import { formatMs } from '@/features/admin/trace-model'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useI18n, useT, type MessageKey } from '@/i18n'
import { useFetch } from '@/lib/use-fetch'

export type AdminAiJobStatus = 'pending' | 'ready' | 'failed'
export type JobStatusFilter = '' | AdminAiJobStatus

export type AdminAiJobSummary = {
  pending: number
  stale: number
  failed_24h: number
  ready_24h: number
}

export type AdminAiJobItem = {
  id: string
  kind: string
  status: AdminAiJobStatus
  stale: boolean
  error_code: string | null
  error_target: string | null
  user_id: string | null
  classroom_id: string | null
  conversation_id: string | null
  started_at: string
  finished_at: string | null
}

export type AdminAiJobsView = {
  summary: AdminAiJobSummary
  items: AdminAiJobItem[]
}

const STATUS_OPTIONS: JobStatusFilter[] = ['', 'pending', 'failed', 'ready']

const STATUS_FILTER_LABEL: Record<JobStatusFilter, MessageKey> = {
  '': 'admin.aiJobs.status.all',
  pending: 'admin.aiJobs.status.pending',
  failed: 'admin.aiJobs.status.failed',
  ready: 'admin.aiJobs.status.ready',
}

const JOB_STATUS_LABEL: Record<AdminAiJobStatus, MessageKey> = {
  pending: 'admin.aiJobs.status.pending',
  failed: 'admin.aiJobs.status.failed',
  ready: 'admin.aiJobs.status.ready',
}

const JOB_STATUS_TONE: Record<AdminAiJobStatus, AdminTone> = {
  pending: 'draft',
  failed: 'error',
  ready: 'active',
}

function statusFrom(raw: string | null): JobStatusFilter {
  return raw === 'pending' || raw === 'failed' || raw === 'ready' ? raw : ''
}

function durationText(item: AdminAiJobItem): string | null {
  if (!item.finished_at) return null
  const ms = Date.parse(item.finished_at) - Date.parse(item.started_at)
  return Number.isFinite(ms) && ms >= 0 ? formatMs(ms) : null
}

export function AdminAiJobsPage() {
  const t = useT()
  const { lang } = useI18n()
  const isDesktop = useMediaQuery('(min-width: 1024px)', true)
  const [params, setParams] = useSearchParams()
  const status = statusFrom(params.get('status'))
  const kind = params.get('kind') ?? ''
  const [kindDraft, setKindDraft] = useState(kind)

  const apiQuery = useMemo(() => {
    const q = new URLSearchParams({ limit: '50' })
    if (status) q.set('status', status)
    if (kind) q.set('kind', kind)
    return q.toString()
  }, [status, kind])

  const view = useFetch<AdminAiJobsView>(`/api/admin/ai-jobs?${apiQuery}`)
  const date = useMemo(
    () => new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'medium' }),
    [lang],
  )
  const number = useMemo(() => new Intl.NumberFormat(lang), [lang])

  const updateFilters = (nextStatus: JobStatusFilter, nextKind: string) => {
    const next = new URLSearchParams()
    if (nextStatus) next.set('status', nextStatus)
    if (nextKind.trim()) next.set('kind', nextKind.trim())
    setParams(next)
  }

  const submitKind = (e: FormEvent) => {
    e.preventDefault()
    updateFilters(status, kindDraft)
  }

  const filtered = Boolean(status || kind)

  return (
    <div className="space-y-6">
      <PageHeader
        title={t('admin.aiJobs.title')}
        description={t('admin.aiJobs.intro')}
        actions={<AutoRefreshControl loading={view.loading} onRefresh={view.reload} />}
      />

      <p className="type-note border-l border-caeruleum py-1 pl-3 text-ink-soft">{t('admin.aiJobs.privacy')}</p>

      {view.data ? (
        <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
          <SummaryCard
            icon={Workflow}
            label={t('admin.aiJobs.summary.pending')}
            value={number.format(view.data.summary.pending)}
          />
          <SummaryCard
            icon={Clock}
            label={t('admin.aiJobs.summary.stale')}
            value={number.format(view.data.summary.stale)}
            tone={view.data.summary.stale > 0 ? 'error' : 'ink'}
          />
          <SummaryCard
            icon={AlertTriangle}
            label={t('admin.aiJobs.summary.failed24h')}
            value={number.format(view.data.summary.failed_24h)}
            tone={view.data.summary.failed_24h > 0 ? 'error' : 'ink'}
          />
          <SummaryCard
            icon={CheckCircle2}
            label={t('admin.aiJobs.summary.ready24h')}
            value={number.format(view.data.summary.ready_24h)}
            tone="aerugo"
          />
        </div>
      ) : null}

      <AdminCard className="space-y-4 p-5">
        <div className="flex flex-wrap items-center gap-2" role="group" aria-label={t('admin.aiJobs.statusLabel')}>
          {STATUS_OPTIONS.map((opt) => (
            <Button
              key={opt || 'all'}
              type="button"
              variant={status === opt ? 'primary' : 'quiet'}
              aria-pressed={status === opt}
              onClick={() => updateFilters(opt, kind)}
            >
              {t(STATUS_FILTER_LABEL[opt])}
            </Button>
          ))}
        </div>

        <form onSubmit={submitKind} className="flex flex-wrap items-end gap-3" noValidate>
          <div className="min-w-0 flex-1 sm:max-w-xs">
            <Field
              id="ai-jobs-kind"
              label={t('admin.aiJobs.kindFilter')}
              value={kindDraft}
              autoComplete="off"
              spellCheck={false}
              placeholder="summary"
              onChange={(e) => setKindDraft(e.target.value)}
            />
          </div>
          <Button type="submit" variant="primary">
            <Search className="size-4" strokeWidth={1.5} aria-hidden="true" />
            {t('admin.diag.apply')}
          </Button>
          {filtered ? (
            <Button
              type="button"
              variant="quiet"
              onClick={() => {
                setKindDraft('')
                updateFilters('', '')
              }}
            >
              <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
              {t('admin.diag.reset')}
            </Button>
          ) : null}
        </form>
      </AdminCard>

      {view.loading && !view.data ? <AdminSectionSkeleton rows={4} /> : null}
      {view.error ? <AdminErrorAlert error={view.error} onRetry={view.reload} /> : null}
      {view.data && view.data.items.length === 0 ? (
        <AdminEmptyState>{filtered ? t('admin.aiJobs.emptyFiltered') : t('admin.aiJobs.empty')}</AdminEmptyState>
      ) : null}

      {view.data?.items.length ? (
        isDesktop ? (
          <div className="overflow-hidden rounded-sm border border-ink-faint bg-surface">
            <table aria-label={t('admin.aiJobs.table')} className="w-full border-collapse text-left">
              <thead>
                <tr className="border-b border-ink-faint bg-paper-deep">
                  <th scope="col" className="type-body-strong px-5 py-3 text-ink">
                    {t('admin.aiJobs.kind')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.aiJobs.statusLabel')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.aiJobs.startedAt')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.trace.duration')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.diag.errorCode')}
                  </th>
                  <th scope="col" className="type-body-strong px-4 py-3 text-ink">
                    {t('admin.diag.related')}
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y divide-ink-faint">
                {view.data.items.map((job) => {
                  const dur = durationText(job)
                  return (
                    <tr key={job.id} className="align-top">
                      <td className="type-body-strong px-5 py-3 text-ink">
                        <div>{job.kind}</div>
                        <div className="mt-1 flex items-center gap-1">
                          <span className="type-note break-all text-ink-soft">{job.id}</span>
                          <CopyIdButton value={job.id} label={t('admin.copy.jobId')} />
                        </div>
                      </td>
                      <td className="px-4 py-3">
                        <div className="flex flex-wrap gap-1.5">
                          <AdminStatusBadge tone={JOB_STATUS_TONE[job.status]}>
                            {t(JOB_STATUS_LABEL[job.status])}
                          </AdminStatusBadge>
                          {job.stale ? (
                            <AdminStatusBadge tone="error">{t('admin.aiJobs.staleBadge')}</AdminStatusBadge>
                          ) : null}
                        </div>
                      </td>
                      <td className="type-body whitespace-nowrap px-4 py-3 text-ink">
                        <time dateTime={job.started_at}>{date.format(new Date(job.started_at))}</time>
                      </td>
                      <td className="type-body px-4 py-3 text-ink tabular-nums">{dur ?? '—'}</td>
                      <td className="type-note break-all px-4 py-3 text-ink-soft">
                        {job.error_code ?? '—'}
                        {job.error_target ? <div className="text-ink-faint">{job.error_target}</div> : null}
                      </td>
                      <td className="px-4 py-3">
                        <div className="flex flex-wrap gap-2">
                          {job.user_id ? (
                            <Button asChild variant="quiet">
                              <Link to={`/admin/diagnostics?user_id=${encodeURIComponent(job.user_id)}`}>
                                {t('admin.diag.sameAccount')}
                              </Link>
                            </Button>
                          ) : null}
                          {job.classroom_id ? (
                            <Button asChild variant="quiet">
                              <Link to={`/admin/diagnostics?classroom_id=${encodeURIComponent(job.classroom_id)}`}>
                                {t('admin.diag.sameClassroom')}
                              </Link>
                            </Button>
                          ) : null}
                        </div>
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <ul aria-label={t('admin.aiJobs.table')} className="space-y-3">
            {view.data.items.map((job) => {
              const dur = durationText(job)
              return (
                <li key={job.id}>
                  <AdminCard className="space-y-3 p-4">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="type-h3 text-ink">{job.kind}</span>
                      <div className="flex flex-wrap gap-1.5">
                        <AdminStatusBadge tone={JOB_STATUS_TONE[job.status]}>
                          {t(JOB_STATUS_LABEL[job.status])}
                        </AdminStatusBadge>
                        {job.stale ? (
                          <AdminStatusBadge tone="error">{t('admin.aiJobs.staleBadge')}</AdminStatusBadge>
                        ) : null}
                      </div>
                    </div>
                    <div className="grid gap-1.5">
                      <Meta
                        icon={Clock}
                        label={t('admin.aiJobs.startedAt')}
                        value={<time dateTime={job.started_at}>{date.format(new Date(job.started_at))}</time>}
                      />
                      {dur ? <Meta icon={Clock} label={t('admin.trace.duration')} value={dur} /> : null}
                      {job.error_code ? (
                        <Meta
                          icon={AlertTriangle}
                          label={t('admin.diag.errorCode')}
                          value={job.error_target ? `${job.error_code} · ${job.error_target}` : job.error_code}
                        />
                      ) : null}
                      <Meta
                        icon={Hash}
                        label="ID"
                        value={
                          <span className="inline-flex items-center gap-1 break-all">
                            <span>{job.id}</span>
                            <CopyIdButton value={job.id} label={t('admin.copy.jobId')} />
                          </span>
                        }
                      />
                    </div>
                    {job.user_id || job.classroom_id ? (
                      <div className="flex flex-wrap gap-2 border-t border-ink-faint pt-2">
                        {job.user_id ? (
                          <Button asChild variant="quiet">
                            <Link to={`/admin/diagnostics?user_id=${encodeURIComponent(job.user_id)}`}>
                              {t('admin.diag.sameAccount')}
                            </Link>
                          </Button>
                        ) : null}
                        {job.classroom_id ? (
                          <Button asChild variant="quiet">
                            <Link to={`/admin/diagnostics?classroom_id=${encodeURIComponent(job.classroom_id)}`}>
                              {t('admin.diag.sameClassroom')}
                            </Link>
                          </Button>
                        ) : null}
                      </div>
                    ) : null}
                  </AdminCard>
                </li>
              )
            })}
          </ul>
        )
      ) : null}
    </div>
  )
}

function SummaryCard({
  icon: Icon,
  label,
  value,
  tone = 'ink',
}: {
  icon: LucideIcon
  label: string
  value: string
  tone?: 'ink' | 'error' | 'aerugo'
}) {
  const color = tone === 'error' ? 'text-error' : tone === 'aerugo' ? 'text-aerugo' : 'text-ink'
  return (
    <AdminCard className="space-y-2 p-5">
      <div className="flex items-center gap-2">
        <Icon className="size-4 shrink-0 text-ink-soft" strokeWidth={1.5} aria-hidden="true" />
        <span className="type-note text-ink-soft">{label}</span>
      </div>
      <p className={`type-h1 tabular-nums ${color}`}>{value}</p>
    </AdminCard>
  )
}
