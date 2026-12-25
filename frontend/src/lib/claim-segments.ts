import type { TFunction } from '@/i18n'
import type { TopicDistribution } from '@/lib/types'

/** 主張依序的配色：三種顏色的實色，再來是同三色的斜線紋（後端最多列 6 群），同一張圖裡不會有兩段長得一樣。 */
const CLAIM_TONES = ['caeruleum', 'ochra', 'aerugo', 'caeruleum-hatch', 'ochra-hatch', 'aerugo-hatch'] as const

export type ClaimTone = (typeof CLAIM_TONES)[number] | 'ink-hatch'

/** 實質主張的群組與配色；「其他」固定墨色斜線。「未明確表態」群改以 `students_without_position` 顯示，留著會重複計算。 */
export function statedClaims(t: TFunction, topic: TopicDistribution) {
  return topic.claims.filter((group) => !group.no_position).map((group, index) => {
    const tone: ClaimTone = group.other ? 'ink-hatch' : (CLAIM_TONES[index] ?? 'ink-hatch')
    return { ...group, label: group.other ? t('dashboard.claims.other') : (group.name ?? ''), tone }
  })
}

/** E11、E12 共用的比例長條：實質主張，最後一段是淡墨的「未表態」（沒有就不顯示）。尚未分組的場數另外用文字寫，不放進長條。 */
export function claimSegments(t: TFunction, topic: TopicDistribution) {
  const claims = statedClaims(t, topic).map(({ label, count, tone }) => ({ label, value: count, tone }))
  if (topic.students_without_position === 0) return claims
  return [...claims, { label: t('dashboard.claims.noPosition'), value: topic.students_without_position, tone: 'neutral' as const }]
}
