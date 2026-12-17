-- 管理頁登錄的獨立語音節點（kind = 'session'，S-21）可設定自己的 bearer 密鑰。
-- 密文與加密金鑰編號的做法與教師 key 相同（TEACHER_KEY_ENCRYPTION_KEYS）；明文不存資料庫。
-- 只有 session 節點能有密鑰，且兩欄要嘛都有、要嘛都沒有。
ALTER TABLE voice_service_nodes
    ADD COLUMN token_key_id text,
    ADD COLUMN token_ciphertext bytea,
    ADD CONSTRAINT voice_service_nodes_token_check CHECK (
        (token_key_id IS NULL) = (token_ciphertext IS NULL)
        AND (token_ciphertext IS NULL OR kind = 'session')
    );
