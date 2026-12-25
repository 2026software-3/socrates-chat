-- 離題檢查的備援模型（可跨供應商，最多三個、有順序，與 system_ai_fallbacks 相同做法）。
-- 主模型仍在 off_topic_model（只有一列）；只往前：新增資料表，不改動既有資料。
CREATE TABLE off_topic_fallbacks (
    position smallint PRIMARY KEY CHECK (position BETWEEN 1 AND 3),
    provider text NOT NULL CHECK (provider ~ '^[a-z0-9_-]{1,64}$'),
    model    text NOT NULL CHECK (btrim(model) <> '' AND char_length(model) <= 200),
    method   text NOT NULL CHECK (method IN ('decisions', 'json'))
);
