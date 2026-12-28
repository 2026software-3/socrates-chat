-- F-18.3、S-07.3 5.4：對擴充前已達成條件的學生補解鎖並入帳。
-- 計算方式與 backend/src/achievements.rs 的即時判定一致；重跑時由唯一鍵擋下，不重複發點。

-- 與即時事件互斥：先鎖成就目錄，和管理者新增成就時的回溯相同。
LOCK TABLE achievements IN SHARE ROW EXCLUSIVE MODE;

WITH days AS (
    SELECT DISTINCT user_id, (completed_at AT TIME ZONE 'Asia/Taipei')::date AS day
    FROM achievement_completion_events
), grouped_days AS (
    SELECT user_id, day - (row_number() OVER (PARTITION BY user_id ORDER BY day))::int AS grp
    FROM days
), reached AS (
    SELECT user_id, 'consecutive_days' AS condition_type, max(streak) AS value
    FROM (SELECT user_id, count(*) AS streak FROM grouped_days GROUP BY user_id, grp) AS runs
    GROUP BY user_id
    UNION ALL
    SELECT user_id, 'completed_conversations', count(*) FROM achievement_completion_events GROUP BY user_id
    UNION ALL
    SELECT user_id, 'distinct_topics', count(DISTINCT topic_id) FROM achievement_completion_events GROUP BY user_id
    UNION ALL
    -- 6 項分數齊全且不是立場型的雷達圖，取每場最低的維度，再取各場最高
    SELECT user_id, 'all_dimensions_score', max(lowest)
    FROM (
        SELECT c.user_id, min(s.value::bigint) AS lowest
        FROM conversation_radar_results r
        JOIN conversations c ON c.id = r.conversation_id
        CROSS JOIN LATERAL jsonb_each_text(r.scores) AS s
        WHERE r.status = 'ready' AND r.rules_version NOT LIKE 'radar-stance-%'
        GROUP BY c.user_id, r.conversation_id
        HAVING count(*) = 6 AND min(s.value::bigint) >= 0 AND max(s.value::bigint) <= 5
    ) AS radars
    GROUP BY user_id
    UNION ALL
    SELECT user_id, 'task_claims', count(*) FROM point_ledger WHERE source_type = 'task' GROUP BY user_id
    UNION ALL
    SELECT user_id, 'part_purchases', count(*) FROM point_ledger
    WHERE source_type = 'purchase' AND unit_price > 0 GROUP BY user_id
), inserted AS (
    INSERT INTO achievement_unlocks (user_id, achievement_id, level)
    SELECT reached.user_id, a.id, a.level
    FROM reached
    JOIN achievements a ON a.enabled AND a.condition_type = reached.condition_type AND a.threshold <= reached.value
    WHERE a.id IN ('steady_thinker', 'hundred_dialogues', 'wide_explorer',
                   'all_rounder', 'task_regular', 'style_collector')
    ON CONFLICT DO NOTHING
    RETURNING user_id, achievement_id, level
)
INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id)
SELECT i.user_id, a.points, 'Achievement ' || i.achievement_id || ' level ' || i.level,
       'achievement', i.achievement_id || ':' || i.level
FROM inserted i JOIN achievements a ON a.id = i.achievement_id AND a.level = i.level
WHERE a.points > 0
ON CONFLICT (user_id, source_type, source_id) DO NOTHING;
