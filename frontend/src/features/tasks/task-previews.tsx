import { useState } from 'react'
import { Trophy } from 'lucide-react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { useI18n } from '@/i18n'
import type { FetchState } from '@/lib/use-fetch'

export function AchievementsPreview() {
  const { t } = useI18n()
  return (
    <section className="space-y-4">
      <h2 className="type-h2">{t('tasks.achievementsTitle')}</h2>
      <div aria-hidden="true" className="flex items-center gap-3">
        <span className="type-note text-ink-soft">{t('tasks.achievementsMeter')}</span>
        <span className="h-2 w-1/2 max-w-106 rounded-full bg-ink-faint" />
      </div>
      <Alert>{t('tasks.achievementsUnavailable')}</Alert>
      <div aria-hidden="true" className="grid grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-4">
        {Array.from({ length: 6 }, (_, index) => (
          <div key={index} className="flex min-h-42 flex-col gap-3 border border-ink-faint bg-paper p-4">
            <Trophy className="size-5 text-ochra" />
            <span className="h-4 w-3/4 bg-paper-deep" />
            <span className="h-3 w-1/2 bg-paper-deep" />
            <span className="mt-auto h-3 w-1/3 self-end bg-paper-deep" />
          </div>
        ))}
      </div>
    </section>
  )
}

const filters = ['all', 'earned', 'spent'] as const
const dayMs = 24 * 60 * 60 * 1000

export function PointsHistoryPreview({ balance }: { balance: FetchState<{ balance: number }> | null }) {
  const { t, lang } = useI18n()
  const [filter, setFilter] = useState<(typeof filters)[number]>('all')
  const labels = { all: t('tasks.historyAll'), earned: t('tasks.historyEarned'), spent: t('tasks.historySpent') }
  const [now] = useState(Date.now)
  const date = new Intl.DateTimeFormat(lang, { day: 'numeric', month: 'numeric', weekday: 'short', timeZone: 'Asia/Taipei' })
  const day = new Intl.DateTimeFormat(lang, { day: 'numeric', timeZone: 'Asia/Taipei' })
  const dates = [t('tasks.historyToday'), t('tasks.historyYesterday'), '']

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
        <figure className="w-full max-w-72 space-y-2">
          <figcaption className="type-note flex flex-wrap items-center gap-2 text-ink-soft">
            {t('tasks.historyWeek')}
            <span className="inline-flex items-center gap-1"><span className="size-2 bg-ochra-graphic" aria-hidden="true" />{labels.earned}</span>
            <span className="inline-flex items-center gap-1"><span className="size-2 bg-ink-faint" aria-hidden="true" />{labels.spent}</span>
          </figcaption>
          <div role="img" aria-label={t('tasks.historyChart')}>
            <div className="grid h-14 place-items-center bg-paper/30"><span className="w-full border-t border-ink-faint" /></div>
            <div aria-hidden="true" className="type-note grid grid-cols-7 text-center text-ink-soft">
              {Array.from({ length: 7 }, (_, i) => <span key={i}>{day.format(now - (6 - i) * dayMs)}</span>)}
            </div>
          </div>
        </figure>
      </div>
      <div role="group" aria-label={t('tasks.historyFilters')} className="flex flex-wrap gap-2">
        {filters.map((value) => (
          <Button key={value} aria-pressed={filter === value} variant={filter === value ? 'primary' : 'quiet'}
            onClick={() => setFilter(value)}>{labels[value]}</Button>
        ))}
      </div>
      <Alert>{t('tasks.historyUnavailable')}</Alert>
      <div className="space-y-5">
        {dates.map((label, index) => (
          <section key={index}>
            <h3 className="type-note border-b border-ink py-1 text-ink-soft">
              {label ? t('tasks.historyRelativeDate', { label, date: date.format(now - index * dayMs) }) : date.format(now - index * dayMs)}
            </h3>
            <div className="h-12 border-b border-ink-faint" aria-hidden="true" />
          </section>
        ))}
      </div>
    </section>
  )
}
