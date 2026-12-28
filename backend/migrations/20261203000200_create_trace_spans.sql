-- Span 儲存（F-42.2、S-09.3「追蹤與錯誤事件」）。
-- 只存白名單屬性：不存請求或回應內容、SQL、URL 查詢字串、使用者或教室識別、IP、錯誤原文。
-- trace_id 可能來自上游的 traceparent，同一個 trace_id 底下可以有多個請求（各有一個 kind = 'request' 的根）。
CREATE TABLE trace_spans (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    trace_id text NOT NULL CHECK (trace_id ~ '^[0-9a-f]{32}$'),
    span_id text NOT NULL CHECK (span_id ~ '^[0-9a-f]{16}$'),
    parent_span_id text CHECK (parent_span_id IS NULL OR parent_span_id ~ '^[0-9a-f]{16}$'),
    kind text NOT NULL CHECK (kind IN ('request', 'component')),
    name text NOT NULL CHECK (char_length(name) <= 128),
    component text CHECK (component IS NULL OR char_length(component) <= 64),
    operation text CHECK (operation IS NULL OR char_length(operation) <= 64),
    target text CHECK (target IS NULL OR char_length(target) <= 64),
    route text CHECK (route IS NULL OR char_length(route) <= 200),
    http_status smallint CHECK (http_status IS NULL OR http_status BETWEEN 100 AND 599),
    status text NOT NULL CHECK (status IN ('ok', 'error')),
    failure_class text CHECK (failure_class IS NULL OR char_length(failure_class) <= 64),
    started_at timestamptz NOT NULL,
    duration_ms bigint NOT NULL CHECK (duration_ms >= 0),
    -- 只有 kind = 'request' 的根 span 帶這兩欄：該請求保存了幾個 span、是否因超過上限而截斷。
    span_count integer CHECK (span_count IS NULL OR span_count >= 1),
    truncated boolean NOT NULL DEFAULT false,
    CHECK ((kind = 'request') = (route IS NOT NULL AND http_status IS NOT NULL AND span_count IS NOT NULL)),
    UNIQUE (trace_id, span_id)
);

CREATE INDEX trace_spans_trace_idx ON trace_spans (trace_id, started_at);
CREATE INDEX trace_spans_slowest_idx ON trace_spans (duration_ms DESC, id DESC) WHERE kind = 'request';
CREATE INDEX trace_spans_route_slowest_idx ON trace_spans (route, duration_ms DESC, id DESC) WHERE kind = 'request';
CREATE INDEX trace_spans_started_idx ON trace_spans (started_at);
