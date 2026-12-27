import { useId } from 'react'
import { useMe } from '@/auth/auth-context'
import { AchievementCard, AchievementCardSkeleton } from '@/components/vedute/achievement-card'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { TaskProgress } from '@/components/vedute/task-card'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useI18n, type MessageKey } from '@/i18n'
import type { LocalizedText } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'
import { useLastSeen } from '@/lib/use-last-seen'
import { achievementBadge } from './achievement-badge'
import { LoadError } from './load-error'

type Level = { level: number; threshold: number; points: number; unlocked_at?: string | null }
type Achievement = {
  id: string
  condition_type: string
  enabled: boolean
  name: LocalizedText
  description: LocalizedText
  progress: number
  levels: Level[]
}

const textKeys = { 'zh-TW': 'zh_tw', en: 'en', es: 'es' } as const
const units: Partial<Record<string, MessageKey>> = {
  completed_conversations: 'tasks.achievementAmount.conversations',
  consecutive_days: 'tasks.achievementAmount.days',
  dimension_score: 'tasks.achievementAmount.score',
  all_dimensions_score: 'tasks.achievementAmount.score',
  first_task_claim: 'tasks.achievementAmount.times',
  task_claims: 'tasks.achievementAmount.times',
  first_purchase: 'tasks.achievementAmount.parts',
  part_purchases: 'tasks.achievementAmount.parts',
  distinct_topics: 'tasks.achievementAmount.topics',
}
const levelNames: Partial<Record<number, MessageKey>> = {
  1: 'tasks.achievementBronze', 2: 'tasks.achievementSilver', 3: 'tasks.achievementGold',
}
const grid = 'grid grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-4'

const unlockTime = ({ unlocked_at }: Level) => unlocked_at ? Date.parse(unlocked_at) : 0

/** A disabled achievement lists only its unlocked levels, so one level alone does not mean it has no others. */
function hasLevels({ id, levels }: Achievement) {
  return levels.length > 1 || levels.some(({ level }) => level > 1) || achievementBadge(id, 2, true) !== undefined
}

/** `seen` is the unlock time the student had seen before; `delayMs` is when a new badge starts to change. */
function AchievementItem({ achievement, seen, delayMs }: { achievement: Achievement; seen: number; delayMs: number }) {
  const { t, lang } = useI18n()
  const { id, levels } = achievement
  const numbers = new Intl.NumberFormat(lang)
  const levelName = ({ level }: Level) => {
    const key = levelNames[level]
    return key ? t(key) : t('tasks.achievementLevel', { level: numbers.format(level) })
  }
  const status = (level: Level) => t(level.unlocked_at ? 'tasks.achievementUnlocked' : 'tasks.achievementLocked')
  const badge = (level: Level) => ({ src: achievementBadge(id, level.level, Boolean(level.unlocked_at)) })

  const top = levels.findLast((level) => level.unlocked_at)
  const next = levels.find((level) => !level.unlocked_at)
  // The text describes the level the student is working towards, or the last one once all are unlocked.
  const described = next ?? levels.at(-1)
  const pictured = top ?? levels[0]
  if (!described || !pictured) return null

  const before = levels.findLast((level) => level.unlocked_at && unlockTime(level) <= seen)
  const unlock = top && unlockTime(top) > seen ? {
    from: { src: before ? achievementBadge(id, before.level, true) : achievementBadge(id, top.level, false) },
    fromLocked: before === undefined,
    delayMs,
  } : undefined

  const tiered = hasLevels(achievement)
  const unit = units[achievement.condition_type]
  const amounts = next && {
    current: numbers.format(Math.min(achievement.progress, next.threshold)),
    goal: numbers.format(next.threshold),
  }
  const amount = amounts && (unit ? t(unit, amounts) : `${amounts.current}/${amounts.goal}`)

  return (
    <AchievementCard
      badge={badge(pictured)}
      title={achievement.name[textKeys[lang]]}
      description={achievement.description[textKeys[lang]].replaceAll('{n}', numbers.format(described.threshold))}
      reward={t('tasks.reward', { points: numbers.format(described.points) })}
      unlocked={top !== undefined}
      statusLabel={top && tiered ? t('tasks.achievementUnlockedLevel', { level: levelName(top) }) : status(pictured)}
      progress={amount && t(top ? 'tasks.achievementNext' : 'tasks.achievementProgress', { amount })}
      levels={tiered ? levels.map((level) => ({
        badge: badge(level),
        label: `${levelName(level)} ${numbers.format(level.threshold)}`,
        statusLabel: status(level),
      })) : undefined}
      unlock={unlock}
    />
  )
}

export function Achievements() {
  const { t, lang } = useI18n()
  const titleId = useId()
  const { data, error, loading, reload } = useFetch<Achievement[]>('/api/achievements')
  const numbers = new Intl.NumberFormat(lang)
  const levels = data?.flatMap((achievement) => achievement.levels) ?? []
  const unlocked = levels.filter((level) => level.unlocked_at).length
  // The API does not tell new unlocks apart, so this browser remembers the latest one each student has seen.
  const lastSeen = useLastSeen(`achievements-seen:${useMe().id}`, Math.max(0, ...levels.map(unlockTime)))
  const still = useMediaQuery('(prefers-reduced-motion: reduce)')

  return (
    <section aria-labelledby={titleId} className="space-y-4">
      <h2 id={titleId} className="type-h2">{t('tasks.achievementsTitle')}</h2>
      {error && <LoadError error={error} loading={loading} onRetry={reload} />}
      {!error && !data && (
        <SkeletonRegion loadingLabel={t('common.loading')} className="space-y-4">
          <Skeleton className="h-5 w-3/4 max-w-md" />
          <div className={grid}>{Array.from({ length: 12 }, (_, index) => <AchievementCardSkeleton key={index} />)}</div>
        </SkeletonRegion>
      )}
      {!error && data?.length === 0 && (
        <p className="type-body border-y border-ink-faint py-6 text-center text-ink-soft">{t('tasks.achievementsEmpty')}</p>
      )}
      {!error && data && data.length > 0 && (
        <>
          <div className="flex items-center gap-3">
            <span className="type-note shrink-0 text-ink-soft lg:type-body-strong">{t('tasks.achievementsMeter')}</span>
            <TaskProgress label={t('tasks.achievementsMeter')} value={unlocked} total={levels.length} />
            <span className="type-note shrink-0 text-ink-soft">{numbers.format(unlocked)}/{numbers.format(levels.length)}</span>
          </div>
          <div className={grid}>
            {data.map((achievement, index) => (
              <AchievementItem key={achievement.id} achievement={achievement}
                seen={still ? Infinity : lastSeen} delayMs={300 + (index % 4) * 120} />
            ))}
          </div>
        </>
      )}
    </section>
  )
}
