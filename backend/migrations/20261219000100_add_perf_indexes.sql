-- 熱路徑查詢索引（只新增，不改動既有 migration）：
-- 1. 對話列表最後訊息時間（LEFT JOIN LATERAL ORDER BY created_at DESC LIMIT 1）
CREATE INDEX IF NOT EXISTS messages_conversation_created_at_idx
    ON messages (conversation_id, created_at DESC);

-- 2. 維度狀態查詢與最後 AI 回覆查詢（ORDER BY seq DESC LIMIT 1 WHERE role = 'ai'）
CREATE INDEX IF NOT EXISTS messages_conversation_ai_seq_idx
    ON messages (conversation_id, seq DESC)
    WHERE role = 'ai';

-- 3. 學生對話列表篩選封存狀態（WHERE user_id = $1 AND (archived_at IS NOT NULL) = $2）
CREATE INDEX IF NOT EXISTS conversations_user_archived_idx
    ON conversations (user_id, (archived_at IS NOT NULL));

-- 4. 個人儀表板最近完成對話（WHERE user_id = $1 ORDER BY ended_at DESC NULLS LAST, id）
-- 不加 WHERE ended_at IS NOT NULL：dashboard::personal 的 WHERE 條件只篩選 user_id 與 summaries.status，
-- 沒帶 ended_at IS NOT NULL，若做成 partial index 查詢規劃器無法選用。
CREATE INDEX IF NOT EXISTS conversations_user_ended_idx
    ON conversations (user_id, ended_at DESC NULLS LAST, id);

-- 5. 點數餘額（/api/points）與個人儀表板累積獲得點數（Index-Only Scan，不需回表）
CREATE INDEX IF NOT EXISTS point_ledger_user_delta_idx
    ON point_ledger (user_id) INCLUDE (delta, source_type);
