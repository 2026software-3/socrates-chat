import { useId } from 'react'
import { useMe } from '@/auth/auth-context'
import { AchievementCard, AchievementCardSkeleton } from '@/components/vedute/achievement-card'
import { Skeleton, SkeletonRegion } from '@/components/vedute/skeleton'
import { TaskProgress } from '@/components/vedute/task-card'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useI18n, type MessageKey } from '@/i18n'
import { formatDate } from '@/lib/format'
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
  const join = (first: string, second: string) => t('tasks.achievementJoin', { first, second })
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
  const amounts = (level: Level) => ({
    current: numbers.format(Math.min(achievement.progress, level.threshold)),
    goal: numbers.format(level.threshold),
  })
  const counted = next && t('tasks.achievementAmount.plain', amounts(next))
  const state = top ? (tiered ? levelName(top) : t('tasks.achievementUnlocked')) : t('tasks.achievementLocked')
  const others = levels.filter((level) => level !== pictured && badge(level).src)
  const [left, right] = others.length === 1 && others[0]!.level > pictured.level ? [undefined, others[0]] : others

  const levelStatus = (level: Level) => {
    if (level.unlocked_at) return join(t('tasks.achievementUnlocked'), formatDate(level.unlocked_at, lang))
    const amount = t(unit ?? 'tasks.achievementAmount.plain', amounts(level))
    return join(t('tasks.achievementLocked'), t('tasks.achievementProgress', { amount }))
  }

  return (
    <AchievementCard
      badge={badge(pictured)}
      behind={{ left: left && badge(left), right: right && badge(right) }}
      title={achievement.name[textKeys[lang]]}
      unlocked={top !== undefined}
      statusPrefix={top && tiered ? t('tasks.achievementUnlockedPrefix') : undefined}
      statusLabel={counted ? join(state, counted) : state}
      value={next ? Math.min(achievement.progress, next.threshold) : 1}
      total={next ? next.threshold : 1}
      description={achievement.description[textKeys[lang]].replaceAll('{n}', numbers.format(described.threshold))}
      levels={levels.map((level) => ({
        badge: badge(level),
        label: tiered ? `${levelName(level)} ${numbers.format(level.threshold)}` : undefined,
        unlocked: Boolean(level.unlocked_at),
        statusLabel: levelStatus(level),
        // The points of an unlocked level may have changed since the student received them.
        reward: level.unlocked_at ? undefined : t('tasks.reward', { points: numbers.format(level.points) }),
      }))}
      closeLabel={t('tasks.achievementClose')}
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
