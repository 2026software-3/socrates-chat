import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { ArrowRight } from 'lucide-react'
import { AdminCard, AdminStatusBadge, type AdminTone } from '@/features/admin/admin-ui'
import { healthOf, useBasicHealth, type Health } from '@/features/admin/basic-health'
import type { AiStatus, SystemStatus } from '@/features/admin/diagnostics-model'
import {
  attentionItems,
  statusReasons,
  type AttentionItem,
  type AttentionKind,
  type StatusReason,
} from '@/features/admin/overview-model'
import type { HealthView, Overall } from '@/features/admin/service-health-model'
import { useI18n, useT, type MessageKey } from '@/i18n'

const OVERALL_LABEL: Record<Overall, MessageKey> = {
  healthy: 'admin.health.overall.healthy',
  degraded: 'admin.health.overall.degraded',
  unhealthy: 'admin.health.overall.unhealthy',
}

const OVERALL_TONE: Record<Overall, AdminTone> = {
  healthy: 'active',
  degraded: 'draft',
  unhealthy: 'error',
}

const AI_LABEL: Record<AiStatus, MessageKey> = {
  no_data: 'admin.overview.ai.no_data',
  ok: 'admin.overview.ai.ok',
  has_failures: 'admin.overview.ai.has_failures',
}

const HEALTH_LABEL: Record<Health, MessageKey> = {
  ok: 'admin.overview.state.ok',
  unavailable: 'admin.overview.state.unavailable',
  unknown: 'admin.overview.state.unknown',
}

const REASON_LABEL: Record<StatusReason, MessageKey> = {
  database: 'admin.overview.reason.database',
  errors: 'admin.overview.reason.errors',
  services: 'admin.overview.reason.services',
  slow: 'admin.overview.reason.slow',
  cleanup: 'admin.overview.reason.cleanup',
}

const ATTENTION_LABEL: Record<AttentionKind, MessageKey> = {
  services: 'admin.overview.attention.services',
  complaints: 'admin.health.openComplaints',
  aiFailures: 'admin.overview.aiFailures',
  invalidOutputs: 'admin.overview.invalidOutputs',
  fingerprints: 'admin.health.activeFingerprints',
  accountLocks: 'admin.overview.accountLocks',
  loginFailures: 'admin.overview.loginFailures',
}

export function SystemStatusCard({
  health,
  status,
  since,
  now,
}: {
  health: HealthView | undefined
  status: SystemStatus | undefined
  since: string
  now: number
}) {
  const t = useT()
  const { lang } = useI18n()
  const basic = useBasicHealth(health === undefined)
  const number = new Intl.NumberFormat(lang)
  const percent = new Intl.NumberFormat(lang, { style: 'percent', maximumFractionDigits: 2 })
  const stats = status?.diagnostics_available ? status.statistics : null
  const items = attentionItems(health, stats)
  // 有任何一項讀不到時，不能說「沒有需要處理的事」
  const complete = Boolean(
    health?.stats_available && stats && health.open_complaints != null && health.active_error_fingerprints != null,
  )
  const requests = health?.requests
  const noData = t('admin.health.noData')

  return (
    <section aria-label={t('admin.health.overall')}>
      <AdminCard className="overflow-hidden">
        <div className="space-y-2 bg-paper-lit px-5 py-4">
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
            {health ? (
              <>
                <AdminStatusBadge tone={OVERALL_TONE[health.status]} data-testid="overall-status">
                  {t(OVERALL_LABEL[health.status])}
                </AdminStatusBadge>
                <Headline health={health} now={now} idle={complete && items.length === 0} />
              </>
            ) : (
              <p className="type-body text-ink">{t('admin.health.fallbackNote')}</p>
            )}
            {health?.maintenance ? (
              <Link to="/admin/announcements" className="type-body-strong inline-flex min-h-11 items-center text-ochra underline">
                {t('admin.overview.maintenanceOn')}
              </Link>
            ) : null}
          </div>
          <dl className="type-note flex flex-wrap gap-x-5 gap-y-1 text-ink-soft tabular-nums">
            <Fact label={t('admin.overview.service')}>
              {t(HEALTH_LABEL[health ? healthOf(status?.service ?? 'ok') : (basic?.service ?? 'unknown')])}
            </Fact>
            <Fact label={t('admin.overview.database')}>
              {t(HEALTH_LABEL[
                health
                  ? health.database.status === 'healthy' ? 'ok' : 'unavailable'
                  : (basic?.database ?? 'unknown')
              ])}
            </Fact>
            {stats ? <Fact label={t('admin.overview.ai')}>{t(AI_LABEL[stats.ai_status])}</Fact> : null}
            {health?.stats_available ? (
              <>
                <Fact label={t('admin.health.requests')}>{requests ? number.format(requests.total) : noData}</Fact>
                <Fact label={t('admin.health.errorRatio')}>
                  {requests ? percent.format(requests.error_5xx_ratio) : noData}
                </Fact>
                <Fact label={t('admin.health.p95')}>
                  {requests ? t('admin.health.p95Value', { ms: number.format(requests.p95_ms) }) : noData}
                </Fact>
              </>
            ) : null}
          </dl>
          {health && !health.stats_available ? (
            <p className="type-note text-ink-soft">{t('admin.health.statsUnavailable')}</p>
          ) : null}
          {status && !stats ? <p className="type-note text-ink-soft">{t('admin.overview.unavailable')}</p> : null}
        </div>
        {items.length > 0 ? (
          <ul className="grid gap-px border-t border-ink-faint bg-ink-faint md:grid-cols-2">
            {items.map((item) => (
              <li key={item.kind} className="bg-surface md:last:odd:col-span-2">
                <AttentionRow
                  item={item}
                  detail={
                    item.kind === 'services' && health
                      ? t('admin.health.servicesSummary', {
                          total: health.services.total,
                          healthy: health.services.healthy,
                        })
                      : item.kind === 'aiFailures' && stats
                        ? t('admin.overview.aiCalls', { count: number.format(stats.ai_calls) })
                        : item.kind === 'invalidOutputs'
                          ? t('admin.overview.invalidOutputsNote')
                          : undefined
                  }
                  to={attentionLink(item.kind, since)}
                  count={number.format(item.count)}
                />
              </li>
            ))}
          </ul>
        ) : null}
      </AdminCard>
    </section>
  )
}

function Headline({ health, now, idle }: { health: HealthView; now: number; idle: boolean }) {
  const t = useT()
  const reasons = statusReasons(health, now)
  if (health.status === 'healthy') {
    return idle ? <p className="type-h3 text-ink">{t('admin.overview.idle')}</p> : null
  }
  if (reasons.length === 0) return null
  return (
    <ul className="flex flex-wrap gap-x-4 gap-y-1">
      {reasons.map((reason) => (
        <li key={reason} className="type-h3 text-ink">
          {t(REASON_LABEL[reason], { total: health.services.total, count: health.services.unhealthy })}
        </li>
      ))}
    </ul>
  )
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex gap-1.5">
      <dt>{label}</dt>
      <dd className="text-ink">{children}</dd>
    </div>
  )
}

function attentionLink(kind: AttentionKind, since: string): string {
  const diagnostics = (extra: Record<string, string>) =>
    `/admin/diagnostics?${new URLSearchParams({ from: since, ...extra }).toString()}`
  switch (kind) {
    case 'services':
      return '/admin/services'
    case 'complaints':
      return '/admin/complaints?status=open'
    case 'fingerprints':
      return '/admin/diagnostics/fingerprints'
    case 'aiFailures':
      return diagnostics({ kind: 'ai' })
    case 'invalidOutputs':
      return diagnostics({ kind: 'ai', failure_class: 'invalid_output' })
    case 'accountLocks':
      return diagnostics({ kind: 'account_lock' })
    case 'loginFailures':
      return diagnostics({ kind: 'login' })
  }
}

function AttentionRow({
  item,
  count,
  detail,
  to,
}: {
  item: AttentionItem
  count: string
  detail?: string
  to: string
}) {
  const t = useT()
  return (
    <Link
      to={to}
      className="flex h-full min-h-14 items-center gap-4 px-5 py-2.5 text-ink no-underline hover:bg-paper-lit focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-chalk"
    >
      <span className="type-h2 min-w-9 shrink-0 tabular-nums">{count}</span>
      <span className="min-w-0 flex-1">
        <span className="type-body-strong block">{t(ATTENTION_LABEL[item.kind])}</span>
        {detail ? <span className="type-note block text-ink-soft">{detail}</span> : null}
      </span>
      <ArrowRight className="size-4 shrink-0 text-chalk" strokeWidth={1.5} aria-hidden="true" />
    </Link>
  )
}
