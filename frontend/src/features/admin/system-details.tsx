import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { CalendarClock, ChevronDown, Clock, Database, Layers, Server, ShieldAlert, type LucideIcon } from 'lucide-react'
import { Button } from '@/components/vedute/button'
import { toggleDetails } from '@/components/vedute/toggle-details'
import { StackBar } from '@/components/vedute/stack-bar'
import { AdminCard, AdminStatusBadge } from '@/features/admin/admin-ui'
import { formatDuration } from '@/features/admin/duration'
import type { HealthView } from '@/features/admin/service-health-model'
import { useI18n, useT } from '@/i18n'

function Item({ icon: Icon, label, children }: { icon: LucideIcon; label: string; children: ReactNode }) {
  return (
    <div className="space-y-1">
      <dt className="type-note flex items-center gap-1.5 text-ink-soft">
        <Icon className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" />
        <span>{label}</span>
      </dt>
      <dd className="type-body-strong text-ink tabular-nums">{children}</dd>
    </div>
  )
}

/** 平常不用看的項目（S-09.3 首頁欄位），預設收合。 */
export function SystemDetails({ health }: { health: HealthView }) {
  const t = useT()
  const { lang } = useI18n()
  const date = new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'short' })
  const { database, services, pool, process, cleanup } = health
  const used = Math.max(0, pool.size - pool.idle)

  return (
    <AdminCard>
      <details className="group">
        <summary onClick={toggleDetails} className="flex min-h-13 cursor-pointer list-none items-center gap-3 px-5 py-3 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-chalk">
          <span className="type-h3 text-ink">{t('admin.overview.details')}</span>
          <span className="type-note hidden text-ink-soft sm:inline">{t('admin.overview.detailsHint')}</span>
          <ChevronDown className="ml-auto size-4 shrink-0 group-open:rotate-180" strokeWidth={1.5} aria-hidden="true" />
        </summary>
        <dl className="grid gap-5 border-t border-ink-faint p-5 sm:grid-cols-2 lg:grid-cols-3">
          <Item icon={Database} label={t('admin.health.database')}>
            {database.response_time_ms === null
              ? t('admin.overview.state.unavailable')
              : t('admin.health.dbTime', { ms: database.response_time_ms })}
          </Item>
          <Item icon={Server} label={t('admin.health.services')}>
            <div className="flex flex-wrap items-center gap-x-5">
              {services.total === 0
                ? t('admin.health.servicesNone')
                : t('admin.health.servicesSummary', { total: services.total, healthy: services.healthy })}
              <Button asChild variant="link" className="-ml-4">
                <Link to="/admin/services">{t('admin.health.servicesLink')}</Link>
              </Button>
            </div>
          </Item>
          <Item icon={Layers} label={t('admin.health.pool')}>
            {t('admin.health.poolValue', { used, idle: pool.idle, max: pool.max })}
            {pool.max > 0 ? (
              <StackBar
                className="mt-2"
                size="sm"
                showLegend={false}
                ariaLabel={t('admin.health.pool')}
                segments={[
                  { label: t('admin.health.pool'), value: used, tone: 'caeruleum' },
                  { label: t('admin.health.pool'), value: pool.idle, tone: 'aerugo' },
                  { label: t('admin.health.pool'), value: Math.max(0, pool.max - pool.size), tone: 'track' },
                ]}
              />
            ) : null}
          </Item>
          <Item icon={Clock} label={t('admin.health.process')}>
            <span>{t('admin.health.uptime', { duration: formatDuration(t, process.uptime_seconds) })}</span>
            <span className="type-note block text-ink-soft">{t('admin.health.version', { version: process.version })}</span>
          </Item>
          <Item icon={ShieldAlert} label={t('admin.health.maintenance')}>
            <Link
              to="/admin/announcements"
              className="inline-flex min-h-11 items-center gap-2 no-underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-chalk"
            >
              <AdminStatusBadge tone={health.maintenance ? 'draft' : 'inactive'}>
                {t(health.maintenance ? 'admin.health.maintenance.on' : 'admin.health.maintenance.off')}
              </AdminStatusBadge>
              <span className="type-note text-chalk underline">{t('admin.health.maintenanceManage')}</span>
            </Link>
          </Item>
          <Item icon={CalendarClock} label={t('admin.health.cleanup')}>
            {cleanup.last_success_at ? (
              <time dateTime={cleanup.last_success_at}>{date.format(new Date(cleanup.last_success_at))}</time>
            ) : (
              <span className="text-ink-soft">{t('admin.health.cleanupNever')}</span>
            )}
          </Item>
        </dl>
      </details>
    </AdminCard>
  )
}
