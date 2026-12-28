-- F-17（#1188）、S-07.1：每位學生目前使用中的造型編號，從沒選過的是造型 1。
-- 放在 users 而不是 student_outfits：還沒儲存過的造型沒有資料列，也可以設為使用中。
ALTER TABLE users ADD COLUMN active_outfit smallint NOT NULL DEFAULT 1 CHECK (active_outfit BETWEEN 1 AND 3);
