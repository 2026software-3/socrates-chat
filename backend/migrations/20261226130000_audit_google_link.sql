-- 稽核：學生連結與取消連結 Google 帳號（link_google、unlink_google）。
-- 程式一直有寫這兩個動作，但約束漏了它們，寫入被拒絕而且錯誤被忽略，所以先前沒有留下紀錄（#971）。
-- 沿用現有約束的內容再加上新的值（只往前）。
DO $$
DECLARE audit_rule text;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT audit_rule
    FROM pg_constraint WHERE conrelid = 'audit_logs'::regclass AND conname = 'audit_logs_action_check';
    ALTER TABLE audit_logs DROP CONSTRAINT audit_logs_action_check;
    EXECUTE format(
        'ALTER TABLE audit_logs ADD CONSTRAINT audit_logs_action_check CHECK ((%s) OR action IN (%L, %L))',
        audit_rule, 'link_google', 'unlink_google'
    );
END;
$$;
