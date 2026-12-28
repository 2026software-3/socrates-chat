-- WARN／ERROR 事件指紋（F-42.3、S-09.3「追蹤與錯誤事件」）。
-- 依程式位置歸類，只存計數與白名單欄位（class、error_code）；不存訊息文字與任何欄位值。
-- 資料量只與程式裡的日誌位置數成正比，不會被請求量灌大。
CREATE TABLE error_fingerprints (
    fingerprint text PRIMARY KEY CHECK (fingerprint ~ '^[0-9a-f]{16}$'),
    level text NOT NULL CHECK (level IN ('warn', 'error')),
    target text NOT NULL CHECK (char_length(target) <= 200),
    location text NOT NULL CHECK (char_length(location) <= 200),
    class text CHECK (class IS NULL OR char_length(class) <= 64),
    error_code text CHECK (error_code IS NULL OR char_length(error_code) <= 64),
    first_seen timestamptz NOT NULL,
    last_seen timestamptz NOT NULL
);

CREATE INDEX error_fingerprints_last_seen_idx ON error_fingerprints (last_seen);

CREATE TABLE error_fingerprint_hourly (
    fingerprint text NOT NULL REFERENCES error_fingerprints (fingerprint) ON DELETE CASCADE,
    hour timestamptz NOT NULL,
    count bigint NOT NULL CHECK (count > 0),
    last_trace_id text CHECK (last_trace_id IS NULL OR last_trace_id ~ '^[0-9a-f]{32}$'),
    PRIMARY KEY (fingerprint, hour)
);

CREATE INDEX error_fingerprint_hourly_hour_idx ON error_fingerprint_hourly (hour);
