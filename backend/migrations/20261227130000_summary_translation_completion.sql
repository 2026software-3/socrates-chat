-- 舊譯文沒有可靠的完成時間，保留 NULL，避免誤發最近完成通知。
ALTER TABLE summary_translations ADD COLUMN completed_at timestamptz;
