import type { TFunction } from '@/i18n'
import type { TopicDistribution } from '@/lib/types'

/** 實質主張的群組；「未明確表態」群改以 `students_without_position` 顯示，留著會重複計算。 */
export function statedClaims(topic: TopicDistribution) {
  return topic.claims.filter((group) => !group.no_position)
}

/** 比例長條最後一段：淡墨的「未表態」。沒有人未表態時不顯示。 */
export function noPositionSegments(t: TFunction, topic: TopicDistribution) {
  return topic.students_without_position > 0
    ? [{ label: t('dashboard.claims.noPosition'), value: topic.students_without_position, tone: 'neutral' as const }]
    : []
}
