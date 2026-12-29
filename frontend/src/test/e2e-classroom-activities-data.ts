export const ACTIVITY_ROOM = '00000000-0000-4000-8000-000000000310'
export const ARCHIVED_ACTIVITY_ROOM = '00000000-0000-4000-8000-000000000311'
export const ACTIVITY_CURSOR = 'next/+opaque=='
/** `closing` 情境：依截止時間由近到遠，第四個不顯示。數字是距離現在幾小時 */
export const CLOSING_ACTIVITIES = [
  ['合成快截止：電車難題', 0.5],
  ['合成快截止：' + 'Responsibility'.repeat(6), 57],
  ['合成快截止：分配正義', 72],
  ['合成快截止：公共利益', 81],
] as const
export const ACTIVITY_TITLES = {
  draft: '合成草稿：公平與日常生活',
  published: '合成進行中活動：正義與責任',
  closed: '合成已停止活動：自由意志',
  archived: '合成已封存活動',
  long: '合成長標題：' + 'Responsibility'.repeat(12),
}
