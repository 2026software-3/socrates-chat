import { useMemo } from 'react'
import { Link, useSearchParams } from 'react-router'
import { Clock, Hash, Tag } from 'lucide-react'
import { PageHeader } from '@/components/page'
import { Button } from '@/components/vedute/button'
import { Meta } from '@/components/vedute/meta'
import {
  AdminCard,
  AdminEmptyState,
  AdminErrorAlert,
  AdminSectionSkeleton,
  AdminStatusBadge,
  PeriodSelector,
} from '@/features/admin/admin-ui'
import { PERIODS, type Period } from '@/features/admin/diagnostics-model'
import type { ErrorFingerprintItem, ErrorFingerprintList } from '@/features/admin/trace-model'
import { useI18n, useT } from '@/i18n'
import { useFetch } from '@/lib/use-fetch'

function periodFrom(value: string | null): Period {
  return PERIODS.find((p) => p === value) ?? '24h'
}

export function ErrorFingerprintsPage() {
  const t = useT()
  const { lang } = useI18n()
  const [params, setParams] = useSearchParams()
  const period = periodFrom(params.get('period'))
  const list = useFetch<ErrorFingerprintList>(`/api/admin/error-fingerprints?period=${period}`)
  const date = useMemo(
    () => new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'medium' }),
    [lang],
  )
  const number = useMemo(() => new Intl.NumberFormat(lang), [lang])

  return (
    <div className="space-y-6">
      <PageHeader title={t('admin.fp.title')} description={t('admin.fp.intro')} />

      <p className="type-note border-l border-caeruleum py-1 pl-3 text-ink-soft">{t('admin.fp.privacy')}</p>

      <nav aria-label={t('admin.diag.related')} className="flex flex-wrap gap-2">
        <Button asChild variant="quiet">
          <Link to="/admin/diagnostics">{t('admin.nav.diagnostics')}</Link>
        </Button>
        <Button asChild variant="quiet">
          <Link to="/admin/traces">{t('admin.trace.link')}</Link>
        </Button>
      </nav>

      <PeriodSelector value={period} onChange={(next) => setParams(next === '24h' ? {} : { period: next })} />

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
  const labels = [item.class, item.error_code].filter(Boolean).join(' · ')
  return (
    <AdminCard className="space-y-3 p-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <AdminStatusBadge tone={item.level === 'ERROR' ? 'error' : 'draft'}>{item.level}</AdminStatusBadge>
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
      <Trend item={item} bucket={bucket} number={number} />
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

function Trend({
  item,
  bucket,
  number,
}: {
  item: ErrorFingerprintItem
  bucket: 'hour' | 'day'
  number: Intl.NumberFormat
}) {
  const t = useT()
  const peak = Math.max(...item.trend.map((p) => p.count), 0)
  if (item.trend.length === 0 || peak === 0) return null
  const height = 24
  return (
    <svg
      viewBox={`0 0 ${item.trend.length} ${height}`}
      preserveAspectRatio="none"
      className="h-8 w-full"
      role="img"
      focusable="false"
      aria-label={t(bucket === 'hour' ? 'admin.fp.trendHour' : 'admin.fp.trendDay', { peak: number.format(peak) })}
    >
      <rect x="0" y={height - 1} width={item.trend.length} height="1" className="fill-ink-faint" />
      {item.trend.map((point, i) => {
        const h = Math.max((point.count / peak) * (height - 1), point.count > 0 ? 1 : 0)
        return <rect key={point.bucket} x={i + 0.1} y={height - 1 - h} width="0.8" height={h} className="fill-caeruleum" />
      })}
    </svg>
  )
}
