-- F-18.3、S-07.3：成就由 6 個、8 級擴充為 12 個、20 級，新增 4 種內建條件型別。

ALTER TABLE achievements
    DROP CONSTRAINT achievements_condition_type_check,
    DROP CONSTRAINT achievements_check,
    ADD CONSTRAINT achievements_condition_type_check CHECK (condition_type IN (
        'completed_conversations', 'consecutive_days', 'dimension_score',
        'first_task_claim', 'first_purchase',
        'distinct_topics', 'all_dimensions_score', 'task_claims', 'part_purchases'
    )),
    ADD CONSTRAINT achievements_threshold_check CHECK (
        CASE
            WHEN condition_type IN ('dimension_score', 'all_dimensions_score') THEN threshold BETWEEN 0 AND 5
            WHEN condition_type IN ('first_task_claim', 'first_purchase') THEN threshold = 1
            ELSE threshold > 0
        END
    );

-- 管理者可能已自行建立相同識別碼的成就；保留管理者的版本，不覆寫也不混入其他等級。
INSERT INTO achievements
    (id, level, condition_type, threshold, points, name_zh_tw, name_en, name_es,
     description_zh_tw, description_en, description_es, sort_order)
SELECT v.id, l.level, v.condition_type, l.threshold, 10, v.name_zh_tw, v.name_en, v.name_es,
       v.description_zh_tw, v.description_en, v.description_es, v.sort_order
FROM (VALUES
    ('steady_thinker', 'consecutive_days', ARRAY[7, 14, 30],
     '持之以恆', 'Steady Thinker', 'Constancia',
     '連續 {n} 天，每天至少完成 1 場對話', 'Complete at least one dialogue a day for {n} days in a row',
     'Completa al menos un diálogo al día durante {n} días seguidos', 9),
    ('hundred_dialogues', 'completed_conversations', ARRAY[100],
     '百場思辨', 'Hundred Dialogues', 'Cien diálogos',
     '累積完成 {n} 場對話', 'Complete {n} dialogues in total', 'Completa {n} diálogos en total', 10),
    ('wide_explorer', 'distinct_topics', ARRAY[10],
     '廣泛涉獵', 'Wide Explorer', 'Mente curiosa',
     '完成 {n} 個不同題目', 'Complete dialogues on {n} different topics',
     'Completa diálogos sobre {n} temas distintos', 11),
    ('all_rounder', 'all_dimensions_score', ARRAY[4],
     '面面俱到', 'All-Rounder', 'Pensamiento completo',
     '在同一場對話中，每個維度都拿到 {n} 分以上', 'Score at least {n} on every dimension in one dialogue',
     'Obtén al menos {n} puntos en todas las dimensiones de un diálogo', 12),
    ('task_regular', 'task_claims', ARRAY[10, 30, 60],
     '任務達人', 'Task Regular', 'Constante en las tareas',
     '累積領取 {n} 次任務獎勵', 'Claim {n} task rewards in total',
     'Reclama {n} recompensas de tareas en total', 13),
    ('style_collector', 'part_purchases', ARRAY[3, 8, 15],
     '造型收藏家', 'Style Collector', 'Coleccionista de estilo',
     '用點數解鎖 {n} 件角色部件', 'Unlock {n} character parts with points',
     'Desbloquea {n} piezas del personaje con puntos', 14)
) AS v (id, condition_type, thresholds, name_zh_tw, name_en, name_es,
        description_zh_tw, description_en, description_es, sort_order)
CROSS JOIN LATERAL unnest(v.thresholds) WITH ORDINALITY AS l (threshold, level)
WHERE NOT EXISTS (SELECT 1 FROM achievements a WHERE a.id = v.id);
