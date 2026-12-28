-- S-21：語音服務節點的種類多一個 `session`（獨立語音節點，socrates-voice repo）。
-- 只往前：改寫 kind 的 CHECK，既有資料不動。
ALTER TABLE voice_service_nodes DROP CONSTRAINT voice_service_nodes_kind_check;
ALTER TABLE voice_service_nodes
    ADD CONSTRAINT voice_service_nodes_kind_check CHECK (kind IN ('asr', 'tts', 'session'));
