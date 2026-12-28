import { useMemo } from 'react'
import { Link, useSearchParams } from 'react-router'
import { Clock, Hash, Tag } from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Button } from '@/components/vedute/button'
import { Meta } from '@/components/vedute/meta'
import { TimeSeriesBarChart } from '@/features/admin/admin-charts'
import {
  AdminCard,
  AdminEmptyState,
  AdminErrorAlert,
  AdminSectionSkeleton,
  AdminStatusBadge,
  AutoRefreshControl,
  PeriodSelector,
} from '@/features/admin/admin-ui'
import { PERIODS, type Period } from '@/features/admin/diagnostics-model'
import {
  FINGERPRINT_LEVELS,
  type ErrorFingerprintItem,
  type ErrorFingerprintList,
  type FingerprintLevelFilter,
} from '@/features/admin/trace-model'
import { useI18n, useT, type MessageKey } from '@/i18n'
import { useFetch } from '@/lib/use-fetch'

function periodFrom(value: string | null): Period {
  return PERIODS.find((p) => p === value) ?? '24h'
}

function levelFrom(value: string | null): FingerprintLevelFilter {
  const normalized = value?.toLowerCase() ?? ''
  return normalized === 'error' || normalized === 'warn' ? normalized : ''
}

const LEVEL_FILTER_LABEL: Record<FingerprintLevelFilter, MessageKey> = {
  '': 'admin.fp.level.all',
  error: 'admin.fp.level.error',
  warn: 'admin.fp.level.warn',
}

export function ErrorFingerprintsPage() {
  const t = useT()
  const { lang } = useI18n()
  const [params, setParams] = useSearchParams()
  const period = periodFrom(params.get('period'))
  const level = levelFrom(params.get('level'))

  const query = new URLSearchParams({ period })
  if (level) query.set('level', level)
  const list = useFetch<ErrorFingerprintList>(`/api/admin/error-fingerprints?${query.toString()}`)

  const date = useMemo(
    () => new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'medium' }),
    [lang],
  )
  const number = useMemo(() => new Intl.NumberFormat(lang), [lang])

  const updateParams = (nextPeriod: Period, nextLevel: FingerprintLevelFilter) => {
    const next = new URLSearchParams()
    if (nextPeriod !== '24h') next.set('period', nextPeriod)
    if (nextLevel) next.set('level', nextLevel)
    setParams(next)
  }

  return (
    <div className="space-y-6">
      <PageHeader
        title={t('admin.fp.title')}
        description={t('admin.fp.intro')}
        actions={<AutoRefreshControl loading={list.loading} onRefresh={list.reload} />}
      />

      <p className="type-note border-l border-caeruleum py-1 pl-3 text-ink-soft">{t('admin.fp.privacy')}</p>

      <nav aria-label={t('admin.diag.related')} className="flex flex-wrap gap-2">
        <Button asChild variant="quiet">
          <Link to="/admin/diagnostics">{t('admin.nav.diagnostics')}</Link>
        </Button>
        <Button asChild variant="quiet">
          <Link to="/admin/traces">{t('admin.trace.link')}</Link>
        </Button>
      </nav>

      <div className="flex flex-wrap items-center justify-between gap-3">
        <PeriodSelector value={period} onChange={(next) => updateParams(next, level)} />
        <div role="group" aria-label={t('admin.fp.levelFilter')} className="flex flex-wrap gap-2">
          {FINGERPRINT_LEVELS.map((opt) => (
            <Button
              key={opt || 'all'}
              type="button"
              variant={opt === level ? 'primary' : 'quiet'}
              aria-pressed={opt === level}
              onClick={() => updateParams(period, opt)}
            >
              {t(LEVEL_FILTER_LABEL[opt])}
            </Button>
          ))}
        </div>
      </div>

      {list.loading && !list.data ? <AdminSectionSkeleton rows={3} /> : null}
      {list.error ? <AdminErrorAlert error={list.error} onRetry={list.reload} /> : null}
      {list.data && list.data.items.length === 0 ? <AdminEmptyState>{t('admin.fp.empty')}</AdminEmptyState> : null}

      {list.data?.items.length ? (
        <ul aria-label={t('admin.fp.list')} className="space-y-3">
          {list.data.items.map((item) => (
            <li key={item.fingerprint}>
              <FingerprintCard item={item} bucket={list.data?.bucket ?? 'hour'} date={date} number={number} />
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  )
}

function FingerprintCard({
  item,
  bucket,
  date,
  number,
}: {
  item: ErrorFingerprintItem
  bucket: 'hour' | 'day'
  date: Intl.DateTimeFormat
  number: Intl.NumberFormat
}) {
  const t = useT()
  const isError = item.level.toLowerCase() === 'error'
  const labels = [item.class, item.error_code].filter(Boolean).join(' · ')
  const peak = Math.max(...item.trend.map((p) => p.count), 0)

  return (
    <AdminCard className="space-y-3 p-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <AdminStatusBadge tone={isError ? 'error' : 'draft'}>{item.level.toUpperCase()}</AdminStatusBadge>
          <h2 className="type-body-strong break-all text-ink">{item.location}</h2>
        </div>
        <span className="type-h3 text-ink tabular-nums">
          {t('admin.fp.total', { count: number.format(item.total) })}
        </span>
      </div>
      <div className="grid gap-1.5">
        <Meta icon={Tag} label={t('admin.fp.target')} value={<span className="break-all">{item.target}</span>} />
        {labels ? <Meta icon={Hash} label={t('admin.fp.labels')} value={<span className="break-all">{labels}</span>} /> : null}
        <Meta
          icon={Clock}
          label={t('admin.fp.firstSeen')}
          value={<time dateTime={item.first_seen}>{date.format(new Date(item.first_seen))}</time>}
        />
        <Meta
          icon={Clock}
          label={t('admin.fp.lastSeen')}
          value={<time dateTime={item.last_seen}>{date.format(new Date(item.last_seen))}</time>}
        />
      </div>
      <TimeSeriesBarChart
        points={item.trend.map((p) => ({ bucket: p.bucket, total: p.count }))}
        bucket={bucket}
        singleTone={isError ? 'error' : 'ochra'}
        height={72}
        ariaLabel={t(bucket === 'hour' ? 'admin.fp.trendHour' : 'admin.fp.trendDay', {
          peak: number.format(peak),
        })}
      />
      {item.last_trace_id ? (
        <div>
          <Button asChild variant="quiet">
            <Link to={`/admin/traces/${item.last_trace_id}`}>{t('admin.fp.latestTrace')}</Link>
          </Button>
        </div>
      ) : null}
    </AdminCard>
  )
}
