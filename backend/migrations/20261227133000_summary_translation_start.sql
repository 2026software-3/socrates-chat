-- 舊列保留 NULL，直到 worker 實際取件。新列先以入列時間計時，每次取件改用該次嘗試的開始時間。
ALTER TABLE summary_translations ADD COLUMN started_at timestamptz;
ALTER TABLE summary_translations ALTER COLUMN started_at SET DEFAULT clock_timestamp();
