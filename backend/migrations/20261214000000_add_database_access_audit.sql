-- 直接存取資料庫的稽核登記（S-09.3：資料庫與備份的每次存取都留紀錄）。
-- 應用程式看不到直接連進資料庫的存取，由管理者以 scripts/db-access/db-access.sh 登記。

-- 稽核動作：保留先前所有切片新增的動作，再加上資料庫存取。
DO $$
DECLARE existing_rule text;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT existing_rule
    FROM pg_constraint WHERE conrelid = 'audit_logs'::regclass AND conname = 'audit_logs_action_check';
    ALTER TABLE audit_logs DROP CONSTRAINT audit_logs_action_check;
    EXECUTE format(
        'ALTER TABLE audit_logs ADD CONSTRAINT audit_logs_action_check CHECK ((%s) OR action = %L)',
        existing_rule,
        'database_accessed'
    );
END;
$$;

-- admin_email 是操作者自己申報的：能直接連進資料庫的人，本來就能改任何資料列。
-- accessed_at 只用於事後補登，理由前面會註明補登時間。reason 不得放對話原文或個資。
CREATE FUNCTION record_database_access(
    admin_email text,
    reason text,
    scope text,
    accessed_at timestamptz DEFAULT NULL
) RETURNS uuid
LANGUAGE plpgsql AS $$
DECLARE
    actor uuid;
    note text := btrim(coalesce(record_database_access.reason, ''), E' \t\r\n');
    entry uuid;
BEGIN
    IF note = '' THEN
        RAISE EXCEPTION 'reason is required';
    END IF;
    IF record_database_access.accessed_at > now() THEN
        RAISE EXCEPTION 'accessed_at is in the future';
    END IF;
    SELECT u.id INTO actor FROM users u
    WHERE u.is_admin AND u.disabled_at IS NULL
      AND u.email = lower(btrim(record_database_access.admin_email));
    IF actor IS NULL THEN
        RAISE EXCEPTION 'not an active system administrator';
    END IF;
    IF record_database_access.accessed_at IS NOT NULL THEN
        note := format('（%s 補登）%s', to_char(now() AT TIME ZONE 'Asia/Taipei', 'YYYY-MM-DD HH24:MI'), note);
    END IF;
    INSERT INTO audit_logs (actor_id, action, target_email, reason, created_at)
    VALUES (actor, 'database_accessed', record_database_access.scope, note,
            coalesce(record_database_access.accessed_at, now()))
    RETURNING id INTO entry;
    RETURN entry;
END;
$$;
