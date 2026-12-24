-- F-19.6、S-07.4：完成事件新增是否為個人練習與題目 ID。
-- 對話與題目刪除後事件仍要能計算，所以題目 ID 不做成外鍵。
-- 對話已刪除而無法得知的舊事件留空，不計入「完成個人練習」與「不同題目」。
ALTER TABLE achievement_completion_events
    ADD COLUMN is_practice boolean,
    ADD COLUMN topic_id uuid;

UPDATE achievement_completion_events e
SET is_practice = c.activity_id IS NULL, topic_id = c.topic_id
FROM conversations c
WHERE c.id = e.conversation_id;
