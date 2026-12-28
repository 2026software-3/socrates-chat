-- 離題檢查用的模型（管理者選的供應商與模型）。沒有這一列時照環境變數的預設，行為不變。
CREATE TABLE off_topic_model (
    singleton  boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    provider   text NOT NULL CHECK (provider ~ '^[a-z0-9_-]{1,64}$'),
    model      text NOT NULL CHECK (btrim(model) <> '' AND char_length(model) <= 200),
    -- 儲存前驗證時測得的呼叫方式：decisions 是決策 API，json 是一般模型的結構化輸出
    method     text NOT NULL CHECK (method IN ('decisions', 'json')),
    updated_by uuid REFERENCES users (id) ON DELETE SET NULL,
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- 稽核：沿用現有約束的內容再加上新的值（只往前）。
DO $$
DECLARE audit_rule text;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT audit_rule
    FROM pg_constraint WHERE conrelid = 'audit_logs'::regclass AND conname = 'audit_logs_action_check';
    ALTER TABLE audit_logs DROP CONSTRAINT audit_logs_action_check;
    EXECUTE format(
        'ALTER TABLE audit_logs ADD CONSTRAINT audit_logs_action_check CHECK ((%s) OR action IN (%L, %L))',
        audit_rule, 'off_topic_model_set', 'off_topic_model_cleared'
    );
END;
$$;
