import type { ReactNode } from 'react'
import { Link } from 'react-router'
import {
  Activity,
  AppWindow,
  ArrowRight,
  CircleCheck,
  Clock,
  Database,
  FileX,
  Fingerprint,
  Flag,
  LogIn,
  Percent,
  Server,
  Sparkles,
  TriangleAlert,
  UserLock,
  type LucideIcon,
} from 'lucide-react'
import { cn } from 'cn'
import { useIconTooltip } from '@/components/vedute/icon-tooltip'
import { InfoHint } from '@/components/vedute/info-hint'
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

/** 正常只畫勾；失敗一定有警示圖示加文字；未知與沒有資料只有文字，不像正常也不像故障。 */
type FactState = 'ok' | 'error' | 'warning' | 'unknown'

const AI_STATE: Record<AiStatus, FactState> = { no_data: 'unknown', ok: 'ok', has_failures: 'warning' }
const HEALTH_STATE: Record<Health, FactState> = { ok: 'ok', unavailable: 'error', unknown: 'unknown' }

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

const ATTENTION_ICON: Record<AttentionKind, LucideIcon> = {
  services: Server,
  complaints: Flag,
  aiFailures: Sparkles,
  invalidOutputs: FileX,
  fingerprints: Fingerprint,
  accountLocks: UserLock,
  loginFailures: LogIn,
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
  const noData = <span className="text-ink-soft">{t('admin.health.noData')}</span>
  const service = health ? healthOf(status?.service ?? 'ok') : (basic?.service ?? 'unknown')
  const database = health
    ? health.database.status === 'healthy' ? 'ok' : 'unavailable'
    : (basic?.database ?? 'unknown')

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
          <div className="type-note flex flex-col gap-x-5 gap-y-2 text-ink-soft lg:flex-row">
            <dl className="flex flex-wrap gap-x-5 gap-y-1">
              <StateFact icon={AppWindow} label={t('admin.overview.service')} state={HEALTH_STATE[service]} text={t(HEALTH_LABEL[service])} />
              <StateFact icon={Database} label={t('admin.overview.database')} state={HEALTH_STATE[database]} text={t(HEALTH_LABEL[database])} />
              {stats ? (
                <StateFact icon={Sparkles} label={t('admin.overview.ai')} state={AI_STATE[stats.ai_status]} text={t(AI_LABEL[stats.ai_status])} />
              ) : null}
            </dl>
            {health?.stats_available ? (
              <dl className="flex flex-wrap gap-x-5 gap-y-1 tabular-nums lg:border-l lg:border-ink-faint lg:pl-5">
                <Fact icon={Activity} label={t('admin.health.requests')}>{requests ? number.format(requests.total) : noData}</Fact>
                <Fact icon={Percent} label={t('admin.health.errorRatio')}>
                  {requests ? percent.format(requests.error_5xx_ratio) : noData}
                </Fact>
                <Fact icon={Clock} label={t('admin.health.p95')}>
                  {requests ? t('admin.health.p95Value', { ms: number.format(requests.p95_ms) }) : noData}
                </Fact>
              </dl>
            ) : null}
          </div>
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
                        : undefined
                  }
                  hint={item.kind === 'invalidOutputs' ? t('admin.overview.invalidOutputsNote') : undefined}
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

/** 代表 AI 的星光用龐貝藍，其餘淡墨（DESIGN.md「圖示」）。 */
function FactIcon({ icon: Icon, className }: { icon: LucideIcon; className?: string }) {
  return (
    <Icon
      className={cn('size-4 shrink-0', Icon === Sparkles ? 'text-caeruleum' : 'text-ink-soft', className)}
      strokeWidth={1.5}
      aria-hidden="true"
    />
  )
}

function Fact({ icon, label, children }: { icon: LucideIcon; label: string; children: ReactNode }) {
  return (
    <div className="flex items-center gap-1.5">
      <dt className="flex items-center gap-1.5">
        <FactIcon icon={icon} />
        {label}
      </dt>
      <dd className="text-ink">{children}</dd>
    </div>
  )
}

const STATE_COLOR: Record<FactState, string> = {
  ok: 'text-aerugo',
  error: 'text-error',
  warning: 'text-ochra',
  unknown: 'text-ink-soft',
}

function StateFact({ icon, label, state, text }: { icon: LucideIcon; label: string; state: FactState; text: string }) {
  const { handlers, tooltip } = useIconTooltip(state === 'ok' ? text : undefined, {})
  const failed = state === 'error' || state === 'warning'
  return (
    <div data-fact-state={state} className="flex items-center gap-1.5" {...handlers}>
      <dt className="flex items-center gap-1.5">
        <FactIcon icon={icon} />
        {label}
      </dt>
      <dd className={cn('flex items-center gap-1', STATE_COLOR[state])}>
        {state === 'ok' ? <CircleCheck className="size-4 shrink-0 text-aerugo" strokeWidth={1.5} aria-hidden="true" /> : null}
        {failed ? <TriangleAlert className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" /> : null}
        <span className={state === 'ok' ? 'sr-only' : undefined}>{text}</span>
      </dd>
      {tooltip}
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

/** 連結用 `after:` 蓋滿整列，說明圖示是它的兄弟、疊在上面：整列可點，按鈕也不會巢狀在連結裡。 */
function AttentionRow({
  item,
  count,
  detail,
  hint,
  to,
}: {
  item: AttentionItem
  count: string
  detail?: string
  hint?: string
  to: string
}) {
  const t = useT()
  const label = t(ATTENTION_LABEL[item.kind])
  return (
    <div className="relative flex h-full min-h-14 items-center gap-4 px-5 py-2.5 text-ink hover:bg-paper-lit">
      <div className="flex min-w-0 flex-1 items-center">
        <Link
          to={to}
          className="flex min-w-0 items-center gap-4 text-ink no-underline outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-chalk"
        >
          <span className="type-h2 min-w-9 shrink-0 tabular-nums">{count}</span>
          <span className="flex min-w-0 items-start gap-2">
            <FactIcon icon={ATTENTION_ICON[item.kind]} className="mt-1.25" />
            <span className="min-w-0">
              <span className="type-body-strong block">{label}</span>
              {detail ? <span className="type-note block text-ink-soft">{detail}</span> : null}
            </span>
          </span>
        </Link>
        {hint ? (
          <InfoHint label={t('common.hint.about', { topic: label })} className="relative z-1">{hint}</InfoHint>
        ) : null}
      </div>
      <ArrowRight className="size-4 shrink-0 text-chalk" strokeWidth={1.5} aria-hidden="true" />
    </div>
  )
}
