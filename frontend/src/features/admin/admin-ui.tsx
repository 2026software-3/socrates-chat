import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { Check, ChevronDown, Copy, RotateCw } from 'lucide-react'
import { cn } from 'cn'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { StatusChip } from '@/components/vedute/status-chip'
import { PERIODS, type Period } from '@/features/admin/diagnostics-model'
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard'
import { errorText, useI18n, useT, type MessageKey } from '@/i18n'
import { isApiError } from '@/lib/api'

const PERIOD_LABEL: Record<Period, MessageKey> = {
  '24h': 'admin.overview.period.24h',
  '7d': 'admin.overview.period.7d',
  '30d': 'admin.overview.period.30d',
}

export type AdminTone = 'active' | 'draft' | 'inactive' | 'error'

export function AdminStatusBadge({
  tone,
  children,
  className,
  role,
  'aria-label': ariaLabel,
  'data-testid': testId,
}: {
  tone: AdminTone
  children: string
  className?: string
  role?: 'status'
  'aria-label'?: string
  'data-testid'?: string
}) {
  if (tone !== 'error' && !role && !ariaLabel && !testId && !className) {
    return <StatusChip tone={tone}>{children}</StatusChip>
  }
  const palette: Record<AdminTone, string> = {
    active: 'border-aerugo bg-aerugo-wash text-aerugo',
    draft: 'border-ochra bg-ochra-wash text-ochra',
    inactive: 'border-ink-faint bg-transparent text-ink-soft',
    error: 'border-error bg-chalk-wash text-error',
  }
  return (
    <span
      role={role}
      aria-label={ariaLabel}
      data-testid={testId}
      className={cn(
        'vedute-status-chip inline-flex shrink-0 items-center whitespace-nowrap border',
        palette[tone],
        className,
      )}
    >
      {children}
    </span>
  )
}

export function AdminCard({
  children,
  className,
}: {
  children: ReactNode
  className?: string
}) {
  return (
    <div
      data-slot="card"
      className={cn('rounded-sm border border-ink bg-surface text-ink', className)}
    >
      {children}
    </div>
  )
}

export function AdminErrorAlert({
  error,
  onRetry,
}: {
  error: unknown
  onRetry?: () => void
}) {
  const t = useT()
  return (
    <Alert kind="error">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <p className="type-body-strong text-error">{errorText(t, error)}</p>
          {isApiError(error) && error.requestId ? (
            <p className="type-note break-all text-ink-soft">{t('common.requestId', { id: error.requestId })}</p>
          ) : null}
          {isApiError(error) && error.traceparent ? (
            <p className="type-note break-all text-ink-soft">
              {t('admin.metrics.traceparent', { id: error.traceparent })}
            </p>
          ) : null}
        </div>
        {onRetry ? (
          <Button type="button" variant="quiet" onClick={onRetry}>
            <RotateCw className="size-4" strokeWidth={1.5} aria-hidden="true" />
            {t('common.retry')}
          </Button>
        ) : null}
      </div>
    </Alert>
  )
}

export function PeriodSelector({
  value,
  onChange,
}: {
  value: Period
  onChange: (period: Period) => void
}) {
  const t = useT()
  return (
    <div role="group" aria-label={t('admin.overview.period')} className="flex flex-wrap gap-2">
      {PERIODS.map((p) => (
        <Button
          key={p}
          type="button"
          variant={p === value ? 'primary' : 'quiet'}
          aria-pressed={p === value}
          onClick={() => onChange(p)}
        >
          {t(PERIOD_LABEL[p])}
        </Button>
      ))}
    </div>
  )
}

export function AdminEmptyState({ children }: { children: ReactNode }) {
  return (
    <p className="type-body rounded-sm border border-dashed border-ink-faint bg-paper/30 p-6 text-center text-ink-soft">
      {children}
    </p>
  )
}

export function AdminSectionSkeleton({ rows = 3 }: { rows?: number }) {
  const t = useT()
  return (
    <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-4">
      <div className="rounded-sm border border-ink-faint bg-surface p-5">
        <div className="flex items-center justify-between gap-4 border-b border-ink-faint pb-3">
          <Skeleton className="h-6 w-36" />
          <Skeleton className="h-6 w-16" />
        </div>
        <div className="mt-4 grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {Array.from({ length: rows }, (_, i) => (
            <div key={i} className="space-y-2">
              <Skeleton className="h-4 w-24" />
              <Skeleton className="h-6 w-3/4" />
            </div>
          ))}
        </div>
      </div>
    </SkeletonRegion>
  )
}

export type RefreshInterval = 0 | 30 | 60

export function AutoRefreshControl({
  loading,
  onRefresh,
  defaultInterval = 0,
}: {
  loading?: boolean
  onRefresh: () => void
  defaultInterval?: RefreshInterval
}) {
  const t = useT()
  const { lang } = useI18n()
  const [intervalSec, setIntervalSec] = useState<RefreshInterval>(defaultInterval)
  const [updatedAt, setUpdatedAt] = useState<Date>(() => new Date())
  const timeFmt = useMemo(
    () => new Intl.DateTimeFormat(lang, { hour: '2-digit', minute: '2-digit', second: '2-digit' }),
    [lang],
  )

  const trigger = () => {
    setUpdatedAt(new Date())
    onRefresh()
  }

  useEffect(() => {
    if (intervalSec === 0) return
    const id = window.setInterval(() => {
      if (typeof document !== 'undefined' && document.hidden) return
      setUpdatedAt(new Date())
      onRefresh()
    }, intervalSec * 1000)
    return () => window.clearInterval(id)
  }, [intervalSec, onRefresh])

  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="type-note text-ink-soft tabular-nums">
        {t('admin.refresh.updatedAt', { time: timeFmt.format(updatedAt) })}
      </span>
      <div className="relative">
        <select
          aria-label={t('admin.refresh.autoLabel')}
          className="vedute-input appearance-none pr-7 py-1 text-ink"
          value={String(intervalSec)}
          onChange={(e) => setIntervalSec(Number(e.target.value) as RefreshInterval)}
        >
          <option value="0">{t('admin.refresh.off')}</option>
          <option value="30">{t('admin.refresh.30s')}</option>
          <option value="60">{t('admin.refresh.60s')}</option>
        </select>
        <ChevronDown
          className="pointer-events-none absolute right-0 top-1/2 size-4 -translate-y-1/2 text-ink-soft"
          strokeWidth={1.5}
          aria-hidden="true"
        />
      </div>
      <Button type="button" variant="quiet" disabled={loading} onClick={trigger}>
        <RotateCw className="size-4" strokeWidth={1.5} aria-hidden="true" />
        {loading ? t('admin.metrics.refreshing') : t('admin.metrics.refresh')}
      </Button>
    </div>
  )
}

export function CopyIdButton({
  value,
  label,
}: {
  value: string
  label: string
}) {
  const t = useT()
  const { isCopied, copyToClipboard } = useCopyToClipboard({ copiedDuration: 2000 })
  return (
    <Button
      type="button"
      variant="ghost"
      aria-label={isCopied ? t('admin.copy.copied') : label}
      onClick={() => copyToClipboard(value)}
    >
      {isCopied ? (
        <Check className="size-4 text-aerugo" strokeWidth={1.5} aria-hidden="true" />
      ) : (
        <Copy className="size-4" strokeWidth={1.5} aria-hidden="true" />
      )}
    </Button>
  )
}
