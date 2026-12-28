const WHEN = '2026-11-01T02:05:00Z'

/** `thresholds` in level order; the first `unlocked` of them are unlocked. */
function achievement(
  id: string, condition_type: string, zh: [string, string], en: [string, string],
  thresholds: number[], unlocked: number, progress: number,
) {
  return {
    id, condition_type, enabled: true, progress,
    name: { zh_tw: zh[0], en: en[0], es: en[0] },
    description: { zh_tw: zh[1], en: en[1], es: en[1] },
    levels: thresholds.map((threshold, index) => ({
      level: index + 1, threshold, points: 10, unlocked_at: index < unlocked ? WHEN : null,
    })),
  }
}

/** The twelve achievements of S-07.3 for one synthetic student. */
export const ACHIEVEMENTS = [
  achievement('first_dialogue', 'completed_conversations', ['初試問答', '完成你的第一場對話'], ['First Dialogue', 'Complete your first dialogue'], [1], 1, 23),
  achievement('dialogue_path', 'completed_conversations', ['思辨之路', '累積完成 {n} 場對話'], ['Path of Inquiry', 'Complete {n} dialogues in total'], [5, 20, 50], 2, 23),
  achievement('sharp_reasoner', 'dimension_score', ['思辨高手', '在任一場對話中，任一維度拿到 5 分'], ['Sharp Reasoner', 'Score 5 on any dimension in any dialogue'], [5], 0, 4),
  achievement('three_day_streak', 'consecutive_days', ['連續三天', '連續 3 天，每天至少完成 1 場對話'], ['Three-Day Streak', 'Complete at least one dialogue a day for 3 days in a row'], [3], 1, 8),
  achievement('first_task_reward', 'first_task_claim', ['第一桶金', '第一次領取任務獎勵'], ['First Reward', 'Claim a task reward for the first time'], [1], 1, 1),
  achievement('first_character_part', 'first_purchase', ['時尚入門', '第一次用點數解鎖角色部件'], ['First Outfit', 'Unlock a character part with points for the first time'], [1], 1, 1),
  achievement('steady_thinker', 'consecutive_days', ['持之以恆', '連續 {n} 天，每天至少完成 1 場對話'], ['Steady Thinker', 'Complete at least one dialogue a day for {n} days in a row'], [7, 14, 30], 1, 8),
  achievement('hundred_dialogues', 'completed_conversations', ['百場思辨', '累積完成 {n} 場對話'], ['Hundred Dialogues', 'Complete {n} dialogues in total'], [100], 0, 23),
  achievement('wide_explorer', 'distinct_topics', ['廣泛涉獵', '完成 {n} 個不同題目'], ['Wide Explorer', 'Complete dialogues on {n} different topics'], [10], 0, 6),
  achievement('all_rounder', 'all_dimensions_score', ['面面俱到', '在同一場對話中，每個維度都拿到 {n} 分以上'], ['All-Rounder', 'Score at least {n} on every dimension in one dialogue'], [4], 0, 2),
  achievement('task_regular', 'task_claims', ['任務達人', '累積領取 {n} 次任務獎勵'], ['Task Regular', 'Claim {n} task rewards in total'], [10, 30, 60], 3, 64),
  achievement('style_collector', 'part_purchases', ['造型收藏家', '用點數解鎖 {n} 件角色部件'], ['Style Collector', 'Unlock {n} character parts with points'], [3, 8, 15], 0, 1),
]
