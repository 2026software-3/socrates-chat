import type { HourlyRequestPoint } from '@/features/admin/service-health-model'
import type { Period } from '@/features/admin/diagnostics-model'
import type { ClaimGroup, LocalizedText, RadarView, TopicDistribution } from '@/lib/types'

/** Synthetic data only. */
const same = (text: string): LocalizedText => ({ zh_tw: text, en: text, es: text })

const dimensions = [
  ['duty', '義務與後果', '行為本身的對錯，和它帶來的結果，哪一個比較重要。'],
  ['agency', '主動與旁觀', '親手造成傷害，和沒有阻止傷害，責任是否相同。'],
  ['number', '人數的份量', '救比較多人，是否足以決定該怎麼做。'],
  ['person', '個人的權利', '能不能為了多數人的利益，犧牲一個人。'],
  ['law', '規則與例外', '一條規則在特殊情況下，能不能破例。'],
].map(([id, name, description]) => ({ id: id!, name: same(name!), description: same(description!) }))

const rounds = [
  [0, -1, 1, 0, -1],
  [1, 0, 2, -1, 0],
  [2, 1, 1, -2, 1],
  [1, 2, 0, 1, 2],
]

export const radarAt = (step: number): RadarView => ({
  scale: 'stance',
  status: 'ready',
  retryable: false,
  dimensions,
  scores: Object.fromEntries(dimensions.map(({ id }, i) => [id, rounds[step % rounds.length]![i]!])),
  rules_version: null,
  completed_at: null,
})

const participation = [[18, 7, 5], [21, 6, 3], [25, 4, 1], [12, 9, 9]]

export const participationAt = (step: number) =>
  ['已完成', '進行中', '未開始'].map((label, i) => ({ label, value: participation[step % participation.length]![i]! }))

const claim = (name: string, count: number, ...reasons: string[]): ClaimGroup =>
  ({ name, other: false, no_position: false, count, reasons })

const groupings: { claims: ClaimGroup[]; undecided: number }[] = [
  { undecided: 3, claims: [
    claim('應該拉桿', 13, '救下五個人的結果比較好。', '什麼都不做也是一種選擇。'),
    claim('不應該拉桿', 8, '拉桿等於親手傷害一個人。'),
    claim('要看那個人是誰', 4, '對家人的責任比較重。'),
  ] },
  { undecided: 2, claims: [
    claim('結果最重要', 10, '五條命比一條命多。'),
    claim('不能主動傷人', 9, '拉桿等於親手傷害一個人。', '沒有人有權決定別人的生死。'),
    claim('旁觀也有責任', 5, '什麼都不做也是一種選擇。'),
    claim('要看彼此的關係', 2, '對家人的責任比較重。'),
  ] },
  { undecided: 4, claims: [
    claim('應該介入', 15, '五條命比一條命多。', '旁觀也有責任。'),
    claim('不應該介入', 9, '沒有人有權決定別人的生死。'),
  ] },
]

export function distributionAt(step: number): TopicDistribution {
  const { claims, undecided } = groupings[step % groupings.length]!
  return {
    topic_id: 'trolley', title: '電車難題', completed: 28, students_participating: 28,
    students_without_position: undecided, claims, ungrouped: 0,
  }
}

/** Repeatable noise, so a replay shows the same chart. */
function noise(seed: number) {
  const x = Math.sin(seed * 12.9898) * 43758.5453
  return x - Math.floor(x)
}

const BUCKETS: Record<Period, number> = { '24h': 24, '7d': 7, '30d': 30 }
const END = Date.UTC(2026, 11, 30, 4)
/** Days start off the hour, so no day shares its key with an hour. */
const DAY_OFFSET = 1_800_000

export function requestsAt(period: Period, step: number): HourlyRequestPoint[] {
  const count = BUCKETS[period]
  const size = period === '24h' ? 3_600_000 : 86_400_000
  const scale = period === '24h' ? 1 : 14
  return Array.from({ length: count }, (_, i) => {
    const wave = 0.45 + 0.4 * Math.sin((i / count) * Math.PI * (period === '24h' ? 2 : 3) - 1)
    // A refresh moves the latest buckets the most, like live traffic does
    const change = step === 0 ? 0 : (noise(i + step * 97) - 0.4) * (i > count * 0.6 ? 90 : 24)
    const ok = Math.round(Math.max(8, 40 + wave * 190 + noise(i + count) * 40 + change) * scale)
    const e4 = Math.round(ok * 0.09 * noise(i * 3 + step))
    const e5 = noise(i * 7 + step) > 0.7 ? Math.round(ok * 0.05) : 0
    return {
      bucket: new Date(END - (period === '24h' ? 0 : DAY_OFFSET) - (count - 1 - i) * size).toISOString(),
      total: ok + e4 + e5, status_2xx: ok, status_3xx: 0, status_4xx: e4, status_5xx: e5,
      p95_ms: Math.round(180 + noise(i * 5 + step * 31) * 260 + wave * 120),
    }
  })
}

export const topics = [
  { id: 't1', numeral: 'Α', title: '電車難題', books: 3, practices: 2, tags: ['倫理'] },
  { id: 't2', numeral: 'Β', title: '說謊一定是錯的嗎？', books: 2, practices: 0, tags: ['倫理'] },
  { id: 't3', numeral: 'Γ', title: '我怎麼知道自己不是在作夢？', books: 4, practices: 1, tags: ['知識'] },
  { id: 't4', numeral: 'Δ', title: '忒修斯之船', books: 1, practices: 0, tags: ['形上'] },
  { id: 't5', numeral: 'Ε', title: '幸福可以被測量嗎？', books: 2, practices: 3, tags: ['倫理'] },
  { id: 't6', numeral: 'ΣΤ', title: '自由意志是不是錯覺？', books: 5, practices: 0, tags: ['形上'] },
]
