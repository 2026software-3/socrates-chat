-- 語音服務節點登錄（S-19.1）：管理者在管理頁新增、編輯、暫停、移除即時語音用的 ASR／TTS 服務，
-- 不必改環境變數或重啟後端。ASR／TTS 是無狀態 HTTP 服務：沒有密鑰、沒有場次綁定。
-- 健康狀態與進行中的請求數不存資料庫（探測結果與記憶體計數）。
CREATE TABLE voice_service_nodes (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name text NOT NULL UNIQUE,
    kind text NOT NULL CHECK (kind IN ('asr', 'tts')),
    -- OpenAI 相容的 base URL（含 /v1），例如 http://10.0.0.5:8101/v1
    url text NOT NULL CHECK (url ~ '^https?://'),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'draining', 'disabled')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- 稽核動作：保留先前所有切片新增的動作，再加上語音服務節點的三個。
DO $$
DECLARE existing_rule text;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT existing_rule
    FROM pg_constraint WHERE conrelid = 'audit_logs'::regclass AND conname = 'audit_logs_action_check';
    ALTER TABLE audit_logs DROP CONSTRAINT audit_logs_action_check;
    EXECUTE format(
        'ALTER TABLE audit_logs ADD CONSTRAINT audit_logs_action_check CHECK ((%s) OR action IN (%L, %L, %L))',
        existing_rule,
        'voice_service_node_create',
        'voice_service_node_update',
        'voice_service_node_delete'
    );
END;
$$;
