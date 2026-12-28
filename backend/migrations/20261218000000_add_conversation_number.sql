-- #990：對話的「TAV.」版號＝這位學生的第幾場對話。建立時保存，之後不遞補、也不重用（待確認）。

-- 先鎖 conversations 再鎖 users，與建立對話取得資料表鎖的順序相同；補號期間不會有新的對話插進來。
ALTER TABLE conversations ADD COLUMN conversation_number integer;
-- 已發出的最大版號。不能改用現有對話的最大值：刪掉最新一場後會重用它的號碼。
ALTER TABLE users ADD COLUMN last_conversation_number integer NOT NULL DEFAULT 0;

-- 既有對話依建立時間補號，時間相同時依 id；已刪除的對話沒有紀錄，不留空號。
UPDATE conversations c SET conversation_number = o.number
FROM (SELECT id, row_number() OVER (PARTITION BY user_id ORDER BY created_at, id) AS number
      FROM conversations) o
WHERE o.id = c.id;
UPDATE users u SET last_conversation_number = o.total
FROM (SELECT user_id, count(*) AS total FROM conversations GROUP BY user_id) o
WHERE o.user_id = u.id;

ALTER TABLE conversations ALTER COLUMN conversation_number SET NOT NULL;
CREATE UNIQUE INDEX conversations_user_number_uniq ON conversations (user_id, conversation_number);

-- 由資料庫編號，所有寫入路徑（含還不知道這個欄位的舊版程式）都適用；自行指定的值一律覆蓋。
-- 同一位學生同時建立時在 users 列上排隊；交易回滾時號碼一併退回。計數放在 users 而不是另一張表：
-- 刪除帳號也先鎖 users 列，兩邊鎖序相同，不會 deadlock。
CREATE FUNCTION assign_conversation_number() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE users SET last_conversation_number = last_conversation_number + 1
    WHERE id = NEW.user_id
    RETURNING last_conversation_number INTO NEW.conversation_number;
    RETURN NEW;
END;
$$;

CREATE TRIGGER assign_conversation_number BEFORE INSERT ON conversations
FOR EACH ROW EXECUTE FUNCTION assign_conversation_number();
