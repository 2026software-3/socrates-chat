-- 診斷事件帶 W3C trace_id（F-42.1、S-09.3「追蹤與錯誤事件」）。既有事件沒有，維持為空。
ALTER TABLE diagnostic_events
    ADD COLUMN trace_id text CHECK (trace_id IS NULL OR trace_id ~ '^[0-9a-f]{32}$');

CREATE INDEX diagnostic_events_trace_idx
    ON diagnostic_events (trace_id, occurred_at DESC)
    WHERE trace_id IS NOT NULL;
