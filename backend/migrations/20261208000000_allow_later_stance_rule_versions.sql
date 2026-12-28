-- 立場雷達的評分提示改版時 rules_version 會升號（radar-stance-v2 起），原本的檢查只認得
-- radar-stance-v1，新版的有號分數（-2..2）與未知維度會被當成舊量尺而違反條件。
-- 改成認所有 radar-stance-* 版本；舊量尺與既有資料的條件不變。
ALTER TABLE conversation_radar_results DROP CONSTRAINT radar_scores_shape;
ALTER TABLE conversation_radar_results ADD CONSTRAINT radar_scores_shape CHECK (
    scores IS NULL OR (
        jsonb_typeof(scores) = 'object'
        AND NOT jsonb_path_exists(scores, 'strict $.* ? (@.type() != "number" || @ != @.floor())')
        AND CASE WHEN rules_version LIKE 'radar-stance-%' THEN
            NOT jsonb_path_exists(scores, 'strict $.* ? (@ < -2 || @ > 2)')
            AND (scores - ARRAY['d1','d2','d3','d4','d5','d6']) = '{}'::jsonb
        ELSE scores <> '{}'::jsonb
            AND NOT jsonb_path_exists(scores, 'strict $.* ? (@ < 0)')
        END
    )
);
