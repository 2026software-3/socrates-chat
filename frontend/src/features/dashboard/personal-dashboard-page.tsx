import { Link } from 'react-router'
import { BarChart3, BookOpen, Calendar, CircleCheck, Coins, FileText, ListChecks, MessageSquare, Trophy } from 'lucide-react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { InfoHint } from '@/components/vedute/info-hint'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { formatDate } from '@/lib/format'
import { errorText, useI18n, useT } from '@/i18n'
import type { PersonalDashboard } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

type PointsBalance = { balance: number }

/** 學生個人檔案（S-18、F-41.17）裡的「統計資料」頁籤內容：自己的討論統計與最近完成的討論。 */
export function PersonalDashboardContent() {
  const t = useT()
  const { lang } = useI18n()
  const { data, error, loading, reload } = useFetch<PersonalDashboard>(`/api/dashboard/me?language=${lang}`)
  const points = useFetch<PointsBalance>('/api/points')

  if (loading && !data) {
    return (
      <SkeletonRegion loadingLabel={t('dashboard.me.loading')} className="space-y-6">
        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          <Skeleton className="h-24 w-full" />
          <Skeleton className="h-24 w-full" />
          <Skeleton className="h-24 w-full" />
        </div>
        <div className="space-y-2.5">
          <Skeleton className="h-6 w-40" />
          <Skeleton className="h-14 w-full" />
          <Skeleton className="h-14 w-full" />
        </div>
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          <Skeleton className="h-28 w-full" />
          <Skeleton className="h-28 w-full" />
        </div>
      </SkeletonRegion>
    )
  }

  if (error) {
    return (
      <Alert kind="error" className="flex flex-wrap items-center justify-between gap-3">
        <span>{errorText(t, error)}</span>
        <Button variant="quiet" onClick={reload}>
          {t('common.retry')}
        </Button>
      </Alert>
    )
  }

  return data ? <Body d={data} points={points.data?.balance ?? null} /> : null
}

function Body({ d, points }: { d: PersonalDashboard; points: number | null }) {
  const t = useT()
  const { lang } = useI18n()
  const inProgress = d.in_progress
  const latest = d.recent[0]
  const maxSessions = Math.max(1, d.total_conversations)

  const statCards = [
    {
      id: 'completed',
      icon: CircleCheck,
      label: t('dashboard.me.completedDiscussions'),
      value: d.completed,
      numeralClass: 'text-aerugo',
      note: latest
        ? t('dashboard.me.latestCompleted', {
            title: latest.title,
            date: latest.ended_at ? formatDate(latest.ended_at, lang) : '',
          })
        : null,
    },
    {
      id: 'in-progress',
      icon: MessageSquare,
      label: t('dashboard.me.inProgressDiscussions'),
      value: inProgress,
      numeralClass: 'text-ink',
      note: inProgress === 0 ? t('dashboard.me.noneInProgress') : null,
    },
    {
      id: 'total',
      icon: ListChecks,
      label: t('dashboard.me.conversations'),
      value: d.total_conversations,
      numeralClass: 'text-ink',
      note: t('dashboard.me.includesPractice'),
    },
  ] as const

  const countRows = [
    { id: 'all', label: t('dashboard.me.rangeAll'), count: d.total_conversations },
    { id: '30d', label: t('dashboard.me.range30d'), count: d.conversations_30d },
    { id: '7d', label: t('dashboard.me.range7d'), count: d.conversations_7d },
  ] as const

  return (
    <div className="max-w-5xl space-y-6">
      <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
        {statCards.map((card) => {
          const Icon = card.icon
          return (
            <div
              key={card.id}
              className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 rounded-sm border border-ink bg-surface px-4 py-3.5 md:flex-col md:flex-nowrap md:items-start md:justify-start md:gap-y-3 md:p-5"
            >
              <div className="flex items-center gap-2 text-ink-soft">
                <Icon className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" />
                <span className="type-note">{card.label}</span>
              </div>
              <p className={`font-serif text-4xl leading-none font-bold tabular-nums ${card.numeralClass}`}>{card.value}</p>
              {card.note ? <p className="type-note basis-full text-ink-soft md:basis-auto">{card.note}</p> : null}
            </div>
          )
        })}
      </div>

      {d.completed === 0 ? (
        <div className="flex flex-col items-center gap-4 rounded-sm border border-ink-faint bg-paper p-6 text-center">
          <p className="type-body text-ink-soft">{t('dashboard.me.empty')}</p>
          <Button asChild>
            <Link to="/">{t('dashboard.me.start')}</Link>
          </Button>
        </div>
      ) : (
        <section className="rounded-sm border border-ink bg-surface" aria-labelledby="me-recent">
          <h2 id="me-recent" className="type-note flex items-center gap-2 px-5 pt-4 text-ink-soft">
            <BookOpen className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" />
            {t('dashboard.me.recent')}
          </h2>
          <ul className="divide-y divide-ink-faint">
            {d.recent.map((r) => (
              <li key={r.conversation_id} className="flex flex-wrap items-center justify-between gap-3 px-5 py-3">
                <div className="flex min-w-0 flex-1 flex-col gap-1">
                  <span className="type-body-strong min-w-0 break-words text-ink">
                    {r.title}
                    {r.title_pending && <> <InfoHint kind="warn" label={t('common.hint.warn')}>{t('admin.dimensions.translationPending')}</InfoHint></>}
                  </span>
                  {r.ended_at ? (
                    <span className="type-note inline-flex items-center gap-1.5 text-ink-soft">
                      <Calendar className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden="true" />
                      {t('dashboard.me.endedOn', { date: formatDate(r.ended_at, lang) })}
                    </span>
                  ) : null}
                </div>
                <Button variant="quiet" asChild>
                  <Link to={`/conversations/${r.conversation_id}`}>
                    <FileText aria-hidden="true" />
                    {t('dashboard.me.viewSummary')}
                  </Link>
                </Button>
              </li>
            ))}
          </ul>
        </section>
      )}

      <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
        <section aria-labelledby="me-count-heading" className="space-y-4 rounded-sm border border-ink bg-surface p-5">
          <h2 id="me-count-heading" className="type-note flex items-center gap-2 text-ink-soft">
            <BarChart3 className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" />
            {t('dashboard.me.countTitle')}
          </h2>
          <div className="space-y-3">
            {countRows.map((row) => {
              const pct = row.count === 0 ? 0 : Math.max(4, Math.round((row.count / maxSessions) * 100))
              return (
                <div key={row.id} className="flex items-center gap-4">
                  <span className="type-body w-20 shrink-0 text-ink">{row.label}</span>
                  <div aria-hidden="true" className="h-2 flex-1 bg-paper">
                    <div className="h-full bg-caeruleum" style={{ width: `${pct}%` }} />
                  </div>
                  <span className="type-body-strong shrink-0 text-ink tabular-nums">
                    {t('dashboard.me.sessions', { count: row.count })}
                  </span>
                </div>
              )
            })}
          </div>
        </section>

        <section aria-labelledby="me-points-heading" className="space-y-2 rounded-sm border border-ink bg-surface p-5">
          <h2 id="me-points-heading" className="type-note flex items-center gap-2 text-ink-soft">
            <Trophy className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" />
            {t('dashboard.me.pointsTitle')}
          </h2>
          <div className="flex items-center justify-between gap-3 border-b border-ink-faint py-3">
            <span className="type-body inline-flex items-center gap-2 text-ink">
              <Coins className="size-4 shrink-0 text-ochra" strokeWidth={1.5} aria-hidden="true" />
              {t('dashboard.me.currentPoints')}
            </span>
            <span className="font-serif text-xl leading-none font-bold text-ochra tabular-nums">
              {points ?? '—'}
            </span>
          </div>
          <div className="flex items-center justify-between gap-3 py-3">
            <span className="type-body inline-flex items-center gap-2 text-ink">
              <Trophy className="size-4 shrink-0 text-ochra" strokeWidth={1.5} aria-hidden="true" />
              {t('dashboard.me.pointsEarned')}
            </span>
            <span className="font-serif text-xl leading-none font-bold text-ochra tabular-nums">
              {d.points_earned}
            </span>
          </div>
        </section>
      </div>
    </div>
  )
}
