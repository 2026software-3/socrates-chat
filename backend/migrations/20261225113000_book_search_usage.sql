-- Manual book lookups and explicit key tests belong to the key, without a classroom.
ALTER TABLE teacher_key_usage
    DROP CONSTRAINT teacher_key_usage_pkey,
    ALTER COLUMN classroom_id DROP NOT NULL,
    ADD CONSTRAINT teacher_key_usage_scope CHECK (classroom_id IS NOT NULL OR provider IN ('google_books', 'brave_search')),
    ADD CONSTRAINT teacher_key_usage_unique UNIQUE NULLS NOT DISTINCT (key_id, classroom_id, provider, model, day);
