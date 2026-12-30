import { useId, useState } from 'react'
import { cn } from 'cn'
import { ArrowRight, CalendarClock, Timer } from 'lucide-react'
import { Link } from 'react-router'
import { Button } from '@/components/vedute/button'
import { Meta } from '@/components/vedute/meta'
import { useI18n, useT } from '@/i18n'
import { api, isApiError } from '@/lib/api'
import { daysFromToday, formatShortDate, spaceCjk } from '@/lib/format'
import type { ListedActivity, Page } from '@/lib/types'
import { useInterval } from '@/lib/use-interval'
import { useServerResource } from '@/lib/use-server-resource'
import { Participation } from './activity-participation'

/** S-04.7（whyhugo 2026-12-30）：3 天內截止才列，最多 3 個。 */
const CLOSING_DAYS = 3
const MAX_ACTIVITIES = 3

/** 和 `daysFromToday` 一樣以日曆日計，畫面寫「還有 3 天」的活動都算在內。 */
function closesBefore(now: number): string {
  const today = new Date(now)
  return new Date(today.getFullYear(), today.getMonth(), today.getDate() + CLOSING_DAYS + 1).toISOString()
}

/** 截止範圍在送出時才算，跨日後不必另外換請求；一併記下教室，換教室時不會沿用上一間的結果。 */
async function loadClosingSoon(classroomId: string, signal: AbortSignal) {
  const query = new URLSearchParams({
    classroom_id: classroomId, closes_before: closesBefore(Date.now()), limit: String(MAX_ACTIVITIES),
  })
  const { items } = await api.get<Page<ListedActivity>>(`/api/activities?${query}`, signal)
  return { classroomId, items }
}

/** 列表依建立時間分頁，快截止的活動可能不在第一頁，所以另外向後端取。 */
export function useClosingSoon(classroomId: string | undefined) {
  const [now, setNow] = useState(Date.now)
  const { data, error, loading, reload } = useServerResource(classroomId ?? null, loadClosingSoon)
  const loaded = data?.classroomId === classroomId ? data?.items : undefined
  // 後端只回已開放的活動，所以每次都重取，排定開放的活動才會出現；前一次還沒結束就等下一次
  useInterval(() => {
    setNow(Date.now())
    if (!loading) reload()
  }, 30_000)
  return {
    activities: loaded?.filter((activity) => !!activity.closes_at && Date.parse(activity.closes_at) > now) ?? [],
    now,
    // 已經有資料時，更新失敗就保留原本的卡片，下次再試
    error: !loaded && isApiError(error) ? error : undefined,
    reload,
  }
}

export function ClosingSoonCard({ activities, now, detailBase, canExtend, onExtend }: {
  activities: readonly ListedActivity[]
  now: number
  detailBase: string | undefined
  canExtend: (activity: ListedActivity) => boolean
  onExtend: (activity: ListedActivity) => void
}) {
  const t = useT()
  const { lang } = useI18n()
  const headingId = useId()
  if (activities.length === 0) return null

  function timeLeft(closesAt: string) {
    const time = spaceCjk(new Intl.DateTimeFormat(lang, { timeStyle: 'short' }).format(new Date(closesAt)))
    const days = daysFromToday(closesAt, now)
    return days <= 0
      ? t('teacher.activities.closingSoon.today', { time })
      : t('teacher.activities.closingSoon.inDays', { date: formatShortDate(closesAt, lang, now), time, days })
  }

  // 只有一個時照 Figma E31 放大、按鈕在下方；多個時排成緊湊的列，桌機的按鈕在右側
  const single = activities.length === 1
  return (
    <section
      aria-labelledby={headingId}
      className="flex flex-col gap-2.5 border border-ochra-graphic bg-ochra-wash p-5 text-ink md:px-8 md:py-6"
    >
      <h2 id={headingId} className="type-note flex items-center gap-2 text-ochra">
        <Timer aria-hidden="true" size={18} strokeWidth={1.5} absoluteStrokeWidth />
        {t('teacher.activities.closingSoon.heading')}
      </h2>
      <ul role="list" className="flex flex-col divide-y divide-ochra-graphic">
        {activities.map((activity) => {
          const title = activity.translations?.[lang]?.title ?? activity.title
          const named = (action: string) => t('teacher.activities.closingSoon.actionNamed', { action, title })
          const view = t('teacher.activities.closingSoon.view')
          const extend = t('teacher.activities.closingSoon.extend')
          return (
            <li
              key={activity.id}
              className={cn('flex flex-col gap-4 py-6 first:pt-0 last:pb-0', !single && 'lg:flex-row lg:items-center lg:justify-between lg:gap-8')}
            >
              <div className="flex min-w-0 flex-col gap-2.5">
                <h3 className={cn('wrap-anywhere', single ? 'type-h2' : 'type-h3')}>{title}</h3>
                <div className="flex flex-wrap gap-x-5 gap-y-1.5">
                  <Meta variant="bibliographic" icon={CalendarClock} value={timeLeft(activity.closes_at!)} />
                  <Participation activity={activity} />
                </div>
              </div>
              <div className="flex shrink-0 flex-wrap gap-2">
                {detailBase ? (
                  <Button asChild>
                    <Link to={`${detailBase}/${activity.id}`} aria-label={named(view)}>{view}<ArrowRight aria-hidden="true" /></Link>
                  </Button>
                ) : null}
                <Button variant="quiet" aria-label={named(extend)} disabled={!canExtend(activity)} onClick={() => onExtend(activity)}>
                  {extend}<CalendarClock aria-hidden="true" />
                </Button>
              </div>
            </li>
          )
        })}
      </ul>
    </section>
  )
}
