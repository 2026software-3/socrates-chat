import { useMemo, useState, type ReactNode } from 'react'
import {
  Activity,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Clock,
  Gauge,
  Globe,
  KeyRound,
  Mic,
  Pencil,
  Plus,
  RotateCw,
  Server,
  Timer,
  Trash2,
  Users,
  type LucideIcon,
} from 'lucide-react'
import { cn } from 'cn'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Expand } from '@/components/vedute/expand'
import { StackBar } from '@/components/vedute/stack-bar'
import {
  AdminCard,
  AdminEmptyState,
  AdminErrorAlert,
  AdminSectionSkeleton,
  AdminStatusBadge,
  AutoRefreshControl,
  PeriodSelector,
  type AdminTone,
} from '@/features/admin/admin-ui'
import { InfoHint } from '@/components/vedute/info-hint'
import { UptimeTimelineStrip } from '@/features/admin/admin-charts'
import type { Period } from '@/features/admin/diagnostics-model'
import { formatDuration } from '@/features/admin/duration'
import { VoiceServiceNodeDialog, type NodeDialogTarget } from '@/features/admin/voice-service-node-dialog'
import { ConfirmDialog, ConfirmFact } from '@/components/vedute/confirm-dialog'
import {
  PERIOD_DAYS,
  serviceText,
  type ServiceRow,
  type ServicesView,
  type ServiceStatus,
  type VoiceNodeRow,
  type VoiceServiceNodeRow,
} from '@/features/admin/service-health-model'
import { errorText, useI18n, useT, type MessageKey } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { useFetch } from '@/lib/use-fetch'

const PERIOD_LABEL: Record<Period, MessageKey> = {
  '24h': 'admin.overview.period.24h',
  '7d': 'admin.overview.period.7d',
  '30d': 'admin.overview.period.30d',
}

type Filter = 'all' | 'healthy' | 'unhealthy' | 'pending'
const FILTERS: Filter[] = ['all', 'healthy', 'unhealthy', 'pending']
const FILTER_LABEL: Record<Filter, MessageKey> = {
  all: 'admin.services.filter.all',
  healthy: 'admin.services.filter.healthy',
  unhealthy: 'admin.services.filter.unhealthy',
  pending: 'admin.services.filter.pending',
}

const STATE_LABEL: Record<ServiceStatus, MessageKey> = {
  healthy: 'admin.services.state.healthy',
  unhealthy: 'admin.services.state.unhealthy',
  checking: 'admin.services.state.checking',
  no_data: 'admin.services.state.no_data',
}

const STATE_TONE: Record<ServiceStatus, AdminTone> = {
  healthy: 'active',
  unhealthy: 'error',
  checking: 'inactive',
  no_data: 'inactive',
}

const STATE_ACCENT: Record<ServiceStatus, string> = {
  healthy: 'border-l-3 border-l-aerugo',
  unhealthy: 'border-l-3 border-l-error',
  checking: 'border-l-3 border-l-ink-soft',
  no_data: 'border-l-3 border-l-ink-soft',
}

const FAILURE_LABEL: Record<string, MessageKey> = {
  connection_failed: 'admin.services.failure.connection_failed',
  timeout: 'admin.services.failure.timeout',
  non_2xx: 'admin.services.failure.non_2xx',
}

const failureText = (t: ReturnType<typeof useT>, code: string) =>
  FAILURE_LABEL[code] ? t(FAILURE_LABEL[code]) : code

const matches = (filter: Filter, status: ServiceStatus) =>
  filter === 'all' ||
  (filter === 'pending' ? status === 'checking' || status === 'no_data' : status === filter)

const EMPTY_CHECKED: Record<string, ServiceRow> = {}

export function ServicesPage() {
  const t = useT()
  const { lang } = useI18n()
  const [period, setPeriod] = useState<Period>('24h')
  const [filter, setFilter] = useState<Filter>('all')
  const view = useFetch<ServicesView>(`/api/admin/services?period_days=${PERIOD_DAYS[period]}`)
  const [checked, setChecked] = useState<{ source: ServicesView | undefined; rows: Record<string, ServiceRow> }>({
    source: undefined,
    rows: {},
  })
  const fresh = checked.source === view.data ? checked.rows : EMPTY_CHECKED
  const [dialog, setDialog] = useState<NodeDialogTarget>()
  const [removing, setRemoving] = useState<VoiceServiceNodeRow>()
  const [removePending, setRemovePending] = useState(false)
  const [removeError, setRemoveError] = useState<unknown>()

  const rows = useMemo(() => {
    const merged = [
      ...(view.data?.services ?? []),
      ...(view.data?.voice_nodes ?? []),
      ...(view.data?.voice_service_nodes ?? []),
    ].map((row) => {
      const latest = fresh[row.name]
      return latest ? { ...row, ...latest, availability: row.availability, recent_events: row.recent_events } : row
    })
    return [...merged].sort((a, b) => Number(b.status === 'unhealthy') - Number(a.status === 'unhealthy'))
  }, [view.data, fresh])

  const failed = view.error !== undefined && view.data === undefined
  const onlyDatabase = view.data !== undefined && rows.every((row) => row.target === null)
  const shown = rows.filter((row) => matches(filter, row.status))

  async function confirmRemove() {
    if (!removing || removePending) return
    setRemovePending(true)
    setRemoveError(undefined)
    try {
      await api.delete(`/api/admin/voice-service-nodes/${removing.id}`)
      setRemoving(undefined)
      view.reload()
    } catch (err) {
      setRemoveError(err)
    } finally {
      setRemovePending(false)
    }
  }

  return (
    <div className="space-y-6">
      <PageHeader
        title={t('admin.services.title')}
        hint={t('admin.services.intro')}
        actions={<AutoRefreshControl loading={view.loading} onRefresh={view.reload} />}
      />

      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-ink-faint pb-4">
        <PeriodSelector value={period} onChange={setPeriod} />
        <Button type="button" variant="quiet" onClick={() => setDialog({ mode: 'create' })}>
          <Plus className="size-4" strokeWidth={1.5} aria-hidden="true" />
          {t('admin.services.nodes.add')}
        </Button>
        <div role="group" aria-label={t('admin.services.filter')} className="flex flex-wrap gap-2">
          {FILTERS.map((f) => (
            <Button
              key={f}
              type="button"
              variant={f === filter ? 'primary' : 'quiet'}
              aria-pressed={f === filter}
              onClick={() => setFilter(f)}
            >
              {t(FILTER_LABEL[f])}
            </Button>
          ))}
        </div>
      </div>

      {view.loading && !view.data && !failed ? <AdminSectionSkeleton rows={6} /> : null}
      {failed ? <AdminErrorAlert error={view.error} onRetry={view.reload} /> : null}

      {view.data ? (
        <div className="space-y-4">
          {!view.data.history_available ? (
            <Alert kind="info">{t('admin.services.historyUnavailable')}</Alert>
          ) : null}
          {onlyDatabase ? (
            <Alert kind="info">
              {t('admin.services.emptyConfig')}
              <InfoHint label={t('admin.services.emptyConfigHow')} className="ml-0">{t('admin.services.emptyConfigSteps')}</InfoHint>
            </Alert>
          ) : null}
          {shown.length === 0 ? (
            <AdminEmptyState>{t('admin.services.filterEmpty')}</AdminEmptyState>
          ) : (
            <ul className="space-y-4">
              {shown.map((row) => (
                <li key={row.name}>
                  <ServiceCard
                    row={row}
                    period={period}
                    historyAvailable={view.data?.history_available ?? false}
                    onEdit={(node) => setDialog({ mode: 'edit', node })}
                    onRemove={(node) => {
                      setRemoveError(undefined)
                      setRemoving(node)
                    }}
                    onChecked={(next) =>
                      setChecked((current) => ({
                        source: view.data,
                        rows: { ...(current.source === view.data ? current.rows : {}), [row.name]: next },
                      }))
                    }
                  />
                </li>
              ))}
            </ul>
          )}
        </div>
      ) : null}

      <VoiceServiceNodeDialog target={dialog} onClose={() => setDialog(undefined)} onSaved={view.reload} />
      {removing ? (
        <ConfirmDialog
          open
          onOpenChange={(open) => !open && setRemoving(undefined)}
          title={t('admin.services.nodes.deleteTitle')}
          description={t('admin.services.nodes.deleteBody')}
          confirmLabel={t('admin.services.nodes.deleteConfirm')}
          destructive
          pending={removePending}
          error={removeError}
          onConfirm={() => void confirmRemove()}
        >
          <ConfirmFact label={t('admin.services.nodes.name') + '：'}>{serviceText(removing.label, lang)}</ConfirmFact>
        </ConfirmDialog>
      ) : null}
    </div>
  )
}

const NODE_STATUS_LABEL = {
  active: 'admin.services.voiceNodes.status.active',
  draining: 'admin.services.voiceNodes.status.draining',
  disabled: 'admin.services.voiceNodes.status.disabled',
} as const satisfies Record<VoiceNodeRow['node_status'], MessageKey>

function ServiceFact({
  icon: Icon,
  label,
  children,
}: {
  icon: LucideIcon
  label: string
  children: ReactNode
}) {
  return (
    <div className="space-y-1">
      <dt className="type-note flex items-center gap-1.5 text-ink-soft">
        <Icon className="size-4 shrink-0 text-ink-soft" strokeWidth={1.5} aria-hidden="true" />
        <span>{label}</span>
      </dt>
      <dd className="type-body text-ink tabular-nums break-words">{children}</dd>
    </div>
  )
}

function VoiceNodeFacts({ row }: { row: VoiceNodeRow }) {
  const t = useT()
  return (
    <>
      <ServiceFact icon={Server} label={t('admin.services.voiceNodes.nodeStatus')}>
        {t(NODE_STATUS_LABEL[row.node_status])}
      </ServiceFact>
      <ServiceFact icon={Users} label={t('admin.services.voiceNodes.sessions')}>
        {row.max_sessions === null
          ? t('admin.services.voiceNodes.sessionsUnlimited', { n: row.sessions })
          : t('admin.services.voiceNodes.sessionsValue', { n: row.sessions, max: row.max_sessions })}
      </ServiceFact>
    </>
  )
}

function VoiceServiceNodeFacts({ row }: { row: VoiceServiceNodeRow }) {
  const t = useT()
  return (
    <>
      <ServiceFact icon={Server} label={t('admin.services.voiceNodes.nodeStatus')}>
        {t(NODE_STATUS_LABEL[row.node_status])}
      </ServiceFact>
      <ServiceFact icon={Mic} label={t('admin.services.nodes.kindFact')}>
        {t(
          row.kind === 'session'
            ? 'admin.services.nodes.kind.session'
            : row.kind === 'asr'
              ? 'admin.services.nodes.kind.asr'
              : 'admin.services.nodes.kind.tts',
        )}
      </ServiceFact>
      <ServiceFact icon={Users} label={t('admin.services.nodes.inFlight')}>
        {row.in_flight}
      </ServiceFact>
      {row.kind === 'session' ? (
        <ServiceFact icon={KeyRound} label={t('admin.services.nodes.tokenFact')}>
          {t(row.token_set ? 'admin.services.nodes.tokenSet' : 'admin.services.nodes.tokenUnset')}
        </ServiceFact>
      ) : null}
    </>
  )
}

function ServiceCard({
  row,
  period,
  historyAvailable,
  onChecked,
  onEdit,
  onRemove,
}: {
  row: ServiceRow | VoiceNodeRow | VoiceServiceNodeRow
  period: Period
  historyAvailable: boolean
  onChecked: (row: ServiceRow) => void
  onEdit: (node: VoiceServiceNodeRow) => void
  onRemove: (node: VoiceServiceNodeRow) => void
}) {
  const t = useT()
  const { lang } = useI18n()
  const date = useMemo(() => new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'medium' }), [lang])
  const percent = useMemo(() => new Intl.NumberFormat(lang, { style: 'percent', maximumFractionDigits: 2 }), [lang])
  const [checking, setChecking] = useState(false)
  const [message, setMessage] = useState<string>()
  const [open, setOpen] = useState(false)
  const name = serviceText(row.label, lang)

  const check = async () => {
    if (checking) return
    setChecking(true)
    setMessage(undefined)
    try {
      onChecked(await api.post<ServiceRow>('/api/admin/services/check', { name: row.name }))
    } catch (e) {
      setMessage(
        isApiError(e) && e.status === 429
          ? t('admin.services.rateLimited')
          : isApiError(e)
            ? errorText(t, e)
            : t('admin.services.checkFailed'),
      )
    } finally {
      setChecking(false)
    }
  }

  const time = (iso: string | null) =>
    iso ? <time dateTime={iso}>{date.format(new Date(iso))}</time> : <span className="text-ink-soft">{t('admin.services.never')}</span>

  const since =
    row.status_since && (row.status === 'healthy' || row.status === 'unhealthy')
      ? t(row.status === 'healthy' ? 'admin.services.since.healthy' : 'admin.services.since.unhealthy', {
          duration: formatDuration(
            t,
            (new Date(row.checked_at ?? row.status_since).getTime() - new Date(row.status_since).getTime()) / 1000,
          ),
        })
      : null

  const shownStatus = checking ? t('admin.services.checking') : t(STATE_LABEL[row.status])
  const badgeText =
    row.status === 'unhealthy' && row.failure
      ? `${shownStatus} · ${failureText(t, row.failure)}`
      : shownStatus

  return (
    <AdminCard className={cn('overflow-hidden', STATE_ACCENT[row.status])}>
      <div className="flex flex-wrap items-start justify-between gap-3 border-b border-ink-faint bg-paper/35 px-5 py-4">
        <div className="min-w-0 space-y-1">
          <h2 data-slot="card-title" className="type-h3 text-ink">
            {name}
          </h2>
          <p className="type-note text-ink-soft">
            {t('admin.services.impact')}：{serviceText(row.impact, lang)}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2.5">
          <AdminStatusBadge
            tone={checking ? 'inactive' : STATE_TONE[row.status]}
            role="status"
            aria-label={`${name}: ${shownStatus}`}
          >
            {badgeText}
          </AdminStatusBadge>
          <Button
            type="button"
            variant="quiet"
            disabled={checking}
            aria-label={t('admin.services.checkNowFor', { name })}
            onClick={() => void check()}
          >
            <RotateCw className="size-4" strokeWidth={1.5} aria-hidden="true" />
            {checking ? t('admin.services.checking') : t('admin.services.checkNow')}
          </Button>
          {'in_flight' in row && !row.read_only ? (
            <>
              <Button
                type="button"
                variant="quiet"
                aria-label={t('admin.services.nodes.editFor', { name })}
                onClick={() => onEdit(row)}
              >
                <Pencil className="size-4" strokeWidth={1.5} aria-hidden="true" />
                {t('admin.services.nodes.edit')}
              </Button>
              <Button
                type="button"
                variant="quiet"
                aria-label={t('admin.services.nodes.deleteFor', { name })}
                onClick={() => onRemove(row)}
              >
                <Trash2 className="size-4" strokeWidth={1.5} aria-hidden="true" />
                {t('admin.services.nodes.delete')}
              </Button>
            </>
          ) : null}
        </div>
      </div>

      <div className="space-y-4 px-5 py-4">
        {message ? <Alert kind="error">{message}</Alert> : null}
        {'in_flight' in row && row.read_only ? (
          <p className="type-note text-ink-soft">{t('admin.services.nodes.envNote')}</p>
        ) : null}

        <dl className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {row.target ? (
            <ServiceFact icon={Globe} label={t('admin.services.target')}>
              <span className="break-all">{row.target}</span>
            </ServiceFact>
          ) : null}

          <ServiceFact icon={Gauge} label={t('admin.services.responseTime')}>
            {row.response_time_ms === null ? '–' : t('admin.services.responseTimeValue', { ms: row.response_time_ms })}
          </ServiceFact>

          <ServiceFact icon={Clock} label={t('admin.services.checkedAt')}>
            {time(row.checked_at)}
          </ServiceFact>

          <ServiceFact icon={CheckCircle2} label={t('admin.services.lastHealthy')}>
            {time(row.last_healthy_at)}
          </ServiceFact>

          <ServiceFact
            icon={Activity}
            label={t('admin.services.availability', { period: t(PERIOD_LABEL[period]) })}
          >
            <span>{row.availability === null ? '–' : percent.format(row.availability)}</span>
            {row.availability !== null ? (
              <StackBar
                className="mt-1.5"
                size="sm"
                showLegend={false}
                ariaLabel={t('admin.services.availability', { period: t(PERIOD_LABEL[period]) })}
                segments={[
                  { label: t('admin.services.state.healthy'), value: row.availability, tone: 'aerugo' },
                  { label: t('admin.services.state.unhealthy'), value: Math.max(0, 1 - row.availability), tone: 'error' },
                ]}
              />
            ) : null}
          </ServiceFact>

          {'in_flight' in row ? (
            <VoiceServiceNodeFacts row={row} />
          ) : 'node_status' in row ? (
            <VoiceNodeFacts row={row} />
          ) : null}

          {since ? (
            <div className="space-y-1">
              <dt className="sr-only">{t(STATE_LABEL[row.status])}</dt>
              <dd className="type-note flex items-center gap-1.5 text-ink-soft">
                <Timer className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" />
                <span>{since}</span>
              </dd>
            </div>
          ) : null}
        </dl>

        <UptimeTimelineStrip
          period={period}
          status={row.status}
          statusSince={row.status_since}
          events={row.recent_events}
          historyAvailable={historyAvailable}
        />

        <div className="border-t border-ink-faint pt-2">
          <Button
            type="button"
            variant="link"
            className="px-0"
            aria-expanded={open}
            onClick={() => setOpen((v) => !v)}
          >
            <span>{open ? t('admin.services.historyHide') : t('admin.services.history')}</span>
            {open ? (
              <ChevronUp className="size-4" strokeWidth={1.5} aria-hidden="true" />
            ) : (
              <ChevronDown className="size-4" strokeWidth={1.5} aria-hidden="true" />
            )}
          </Button>

          <Expand open={open} className="pt-2">
              {historyAvailable && row.recent_events.length > 0 ? (
                <ul className="divide-y divide-ink-faint border-t border-ink-faint">
                  {row.recent_events.map((event, i) => (
                    <li key={`${event.occurred_at}-${i}`} className="flex flex-wrap items-center gap-x-3 gap-y-1.5 py-2.5">
                      <time dateTime={event.occurred_at} className="type-note text-ink-soft">
                        {date.format(new Date(event.occurred_at))}
                      </time>
                      <AdminStatusBadge tone={STATE_TONE[event.status]}>
                        {t(STATE_LABEL[event.status])}
                      </AdminStatusBadge>
                      {event.failure ? (
                        <AdminStatusBadge tone="error">{failureText(t, event.failure)}</AdminStatusBadge>
                      ) : null}
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="type-note text-ink-soft">
                  {historyAvailable ? t('admin.services.historyEmpty') : t('admin.services.historyUnavailable')}
                </p>
              )}
          </Expand>
        </div>
      </div>
    </AdminCard>
  )
}
