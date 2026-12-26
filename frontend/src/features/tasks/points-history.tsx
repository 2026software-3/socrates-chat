import { useId, useState } from 'react'
import { ListChecks, MessageCircle, SlidersHorizontal, Store, Trophy, type LucideIcon } from 'lucide-react'
import { cn } from 'cn'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { errorText, useI18n, type MessageKey } from '@/i18n'
import type { ApiError } from '@/lib/api'
import { useFetch, usePagedFetch, type FetchState } from '@/lib/use-fetch'

type PointsEntry = {
  created_at: string
  source: 'conversation' | 'achievement' | 'task' | 'purchase' | 'admin_adjustment'
  task_period: 'daily' | 'weekly' | null
  delta: number
  balance_after: number
}
type DailyPoints = { date: string; earned: number; spent: number }

const filters = ['all', 'earned', 'spent'] as const
type Filter = (typeof filters)[number]

const filterLabels: Record<Filter, MessageKey> = {
  all: 'tasks.historyAll', earned: 'tasks.historyEarned', spent: 'tasks.historySpent',
}
const sources: Record<PointsEntry['source'], { icon: LucideIcon; label: MessageKey }> = {
  conversation: { icon: MessageCircle, label: 'tasks.historyConversation' },
  achievement: { icon: Trophy, label: 'tasks.historyAchievement' },
  task: { icon: ListChecks, label: 'tasks.nav' },
  purchase: { icon: Store, label: 'tasks.historyPurchase' },
  admin_adjustment: { icon: SlidersHorizontal, label: 'tasks.historyAdjustment' },
}
const periodLabels = { daily: 'tasks.dailyGroup', weekly: 'tasks.weeklyGroup' } as const

const DAY_MS = 86_400_000
const timeZone = 'Asia/Taipei'
const isoDay = new Intl.DateTimeFormat('en-CA', { timeZone, year: 'numeric', month: '2-digit', day: '2-digit' })
const noon = (date: string) => new Date(`${date}T12:00:00+08:00`)

function LoadError({ error, loading, onRetry }: { error: ApiError; loading: boolean; onRetry: () => void }) {
  const { t } = useI18n()
  return (
    <Alert kind="error">
      <span>{errorText(t, error)}</span>
      {error.requestId && <span>{t('common.requestId', { id: error.requestId })}</span>}
      <Button variant="link" onClick={onRetry} disabled={loading}>{t('common.retry')}</Button>
    </Alert>
  )
}

function WeekChart() {
  const { t, lang } = useI18n()
  const captionId = useId()
  const { data, error, loading, reload } = useFetch<DailyPoints[]>('/api/points/daily')
  const day = new Intl.DateTimeFormat(lang, { day: 'numeric', timeZone })
  const fullDate = new Intl.DateTimeFormat(lang, { day: 'numeric', month: 'long', timeZone })
  const numbers = new Intl.NumberFormat(lang)
  const max = Math.max(1, ...(data ?? []).flatMap(({ earned, spent }) => [earned, spent]))
  const height = (points: number) => ({ height: `${(points / max) * 100}%` })

  if (error) return <LoadError error={error} loading={loading} onRetry={reload} />
  return (
    <figure className="w-full max-w-72 space-y-2">
      <figcaption className="type-note flex flex-wrap items-center gap-2 text-ink-soft">
        <span>{t('tasks.historyWeek')}</span>
        <span id={captionId} className="sr-only">{t('tasks.historyChart')}</span>
        <span className="inline-flex items-center gap-1"><span className="size-2 bg-ochra-graphic" aria-hidden="true" />{t('tasks.historyEarned')}</span>
        <span className="inline-flex items-center gap-1"><span className="size-2 bg-ink-faint" aria-hidden="true" />{t('tasks.historySpent')}</span>
      </figcaption>
      {data ? (
        <ul aria-labelledby={captionId} className="grid grid-cols-7">
          {data.map(({ date, earned, spent }) => (
            <li key={date}>
              <span className="sr-only">
                {t('tasks.historyDay', { date: fullDate.format(noon(date)), earned: numbers.format(earned), spent: numbers.format(spent) })}
              </span>
              <div aria-hidden="true">
                <div className="flex h-8 items-end justify-center border-b border-ink-faint">
                  {earned > 0 && <span className="min-h-0.5 w-3 bg-ochra-graphic" style={height(earned)} />}
                </div>
                <div className="flex h-8 items-start justify-center">
                  {spent > 0 && <span className="min-h-0.5 w-3 bg-ink-faint" style={height(spent)} />}
                </div>
                <p className="type-note text-center text-ink-soft">{day.format(noon(date))}</p>
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <SkeletonRegion loadingLabel={t('common.loading')}><Skeleton className="h-21 w-full" /></SkeletonRegion>
      )}
    </figure>
  )
}

function EntryRow({ entry }: { entry: PointsEntry }) {
  const { t, lang } = useI18n()
  const numbers = new Intl.NumberFormat(lang)
  const time = new Intl.DateTimeFormat(lang, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone })
  const { icon: Icon, label } = sources[entry.source]
  const earned = entry.delta > 0
  return (
    <li className="flex items-center gap-3 border-b border-ink-faint py-3">
      <span aria-hidden="true" className={cn(
        'grid size-9 shrink-0 place-items-center border md:size-10',
        earned ? 'border-ochra-graphic bg-ochra-wash text-ochra' : 'border-ink-faint bg-paper-deep text-ink',
      )}>
        <Icon className="size-5" />
      </span>
      <div className="min-w-0 flex-1">
        <p className="type-body-strong wrap-break-word">{t(entry.task_period ? periodLabels[entry.task_period] : label)}</p>
        <p className="type-note text-ink-soft"><time dateTime={entry.created_at}>{time.format(new Date(entry.created_at))}</time></p>
      </div>
      <div className="shrink-0 text-right tabular-nums">
        <p className={cn('type-body-strong', earned ? 'text-ochra' : 'text-ink')}>
          {earned ? '+' : '−'} {numbers.format(Math.abs(entry.delta))}
        </p>
        <p className="type-note text-ink-soft">{t('tasks.historyBalance', { points: numbers.format(entry.balance_after) })}</p>
      </div>
    </li>
  )
}

function DayGroup({ date, entries }: { date: string; entries: PointsEntry[] }) {
  const { t, lang } = useI18n()
  const titleId = useId()
  const [now] = useState(Date.now)
  const format = new Intl.DateTimeFormat(lang, { day: 'numeric', month: 'numeric', weekday: 'short', timeZone })
  const formatted = format.format(noon(date))
  const relative = date === isoDay.format(now) ? t('tasks.historyToday')
    : date === isoDay.format(now - DAY_MS) ? t('tasks.historyYesterday') : null
  return (
    <section aria-labelledby={titleId}>
      <h3 id={titleId} className="type-note border-b border-ink py-1 text-ink-soft">
        {relative ? t('tasks.historyRelativeDate', { label: relative, date: formatted }) : formatted}
      </h3>
      <ul>
        {/* The API gives no identifier; entries are only ever appended, so the position is stable. */}
        {entries.map((entry, index) => <EntryRow key={index} entry={entry} />)}
      </ul>
    </section>
  )
}

function EntryList({ filter }: { filter: Filter }) {
  const { t } = useI18n()
  const list = usePagedFetch<PointsEntry>(filter === 'all' ? '/api/points/history' : `/api/points/history?direction=${filter}`)

  if (list.error) return <LoadError error={list.error} loading={list.loading} onRetry={list.reload} />
  if (!list.items) {
    return (
      <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-3">
        <Skeleton className="h-5 w-32" />
        {[0, 1, 2].map((row) => <Skeleton key={row} className="h-12 w-full" />)}
      </SkeletonRegion>
    )
  }
  if (list.items.length === 0) {
    return (
      <p className="type-body border-y border-ink-faint py-6 text-center text-ink-soft">
        {t(filter === 'all' ? 'tasks.historyEmpty' : 'tasks.historyNoMatch')}
      </p>
    )
  }
  const days = new Map<string, PointsEntry[]>()
  for (const entry of list.items) {
    const date = isoDay.format(new Date(entry.created_at))
    days.set(date, [...(days.get(date) ?? []), entry])
  }
  return (
    <div className="space-y-5">
      {[...days].map(([date, entries]) => <DayGroup key={date} date={date} entries={entries} />)}
      {list.moreError ? <LoadError error={list.moreError} loading={list.loadingMore} onRetry={list.loadMore} />
        : list.hasMore && (
          <Button variant="quiet" onClick={list.loadMore} disabled={list.loadingMore}>
            {t(list.loadingMore ? 'common.loadingMore' : 'common.loadMore')}
          </Button>
        )}
    </div>
  )
}

export function PointsHistory({ balance }: { balance: FetchState<{ balance: number }> | null }) {
  const { t, lang } = useI18n()
  const [filter, setFilter] = useState<Filter>('all')

  return (
    <section className="max-w-235 space-y-5">
      <h2 className="sr-only">{t('tasks.historyTitle')}</h2>
      <div className="flex flex-col gap-4 border border-ink bg-surface px-5 py-4 md:flex-row md:items-center md:gap-8">
        <div className="space-y-1">
          <p className="type-note text-ink-soft">{t('tasks.currentBalance')}</p>
          {balance?.error ? (
            <Alert kind="error">
              <span>{t('tasks.balanceError')}</span>
              <Button variant="link" onClick={balance.reload} disabled={balance.loading}>{t('common.retry')}</Button>
            </Alert>
          ) : balance?.data ? (
            <p className="type-h1 text-ochra tabular-nums">{balance.data.balance.toLocaleString(lang)}</p>
          ) : balance?.loading ? (
            <SkeletonRegion loadingLabel={t('common.loading')}><Skeleton className="h-9 w-24" /></SkeletonRegion>
          ) : null}
        </div>
        <WeekChart />
      </div>
      <div role="group" aria-label={t('tasks.historyFilters')} className="flex flex-wrap gap-2">
        {filters.map((value) => (
          <Button key={value} aria-pressed={filter === value} variant={filter === value ? 'primary' : 'quiet'}
            onClick={() => setFilter(value)}>{t(filterLabels[value])}</Button>
        ))}
      </div>
      <EntryList filter={filter} />
    </section>
  )
}
