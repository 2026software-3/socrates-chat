-- 題目編輯與雷達計分會用到的完整內容：六個維度的三語名稱、說明，以及五級評分準則。
CREATE FUNCTION topic_dimension_content_valid(payload jsonb)
RETURNS boolean LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    dimension jsonb;
    field_name text;
    language_name text;
    text_value jsonb;
    max_length integer;
BEGIN
    IF jsonb_typeof(payload) IS DISTINCT FROM 'array' THEN
        RETURN false;
    END IF;
    IF jsonb_array_length(payload) <> 6 THEN
        RETURN false;
    END IF;
    FOR dimension IN SELECT value FROM jsonb_array_elements(payload) LOOP
        FOREACH field_name IN ARRAY ARRAY['name', 'description'] LOOP
            max_length := CASE WHEN field_name = 'name' THEN 100 ELSE 500 END;
            FOREACH language_name IN ARRAY ARRAY['zh_tw', 'en', 'es'] LOOP
                text_value := dimension->field_name->language_name;
                IF jsonb_typeof(text_value) IS DISTINCT FROM 'string'
                   OR (text_value #>> '{}') !~ '[^[:space:]]'
                   OR length(text_value #>> '{}') > max_length THEN
                    RETURN false;
                END IF;
            END LOOP;
        END LOOP;
        IF jsonb_typeof(dimension->'rubric') IS DISTINCT FROM 'array' THEN
            RETURN false;
        END IF;
        IF jsonb_array_length(dimension->'rubric') <> 5 THEN
            RETURN false;
        END IF;
        FOR text_value IN SELECT value FROM jsonb_array_elements(dimension->'rubric') LOOP
            IF jsonb_typeof(text_value) IS DISTINCT FROM 'string'
               OR (text_value #>> '{}') !~ '[^[:space:]]'
               OR length(text_value #>> '{}') > 500 THEN
                RETURN false;
            END IF;
        END LOOP;
    END LOOP;
    RETURN true;
END;
$$;

-- 只檢查新寫入或有變動的維度。改用 CHECK 的話，一筆不完整的舊資料就會讓部署失敗；
-- 加上 NOT VALID 也不行：開始對話會更新題目列，學生會因此無法開始對話。
CREATE FUNCTION check_topic_dimension_content() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.dimensions IS NOT DISTINCT FROM OLD.dimensions THEN
        RETURN NEW;
    END IF;
    IF NOT topic_dimension_content_valid(NEW.dimensions) THEN
        RAISE EXCEPTION 'topic dimensions are incomplete'
            USING ERRCODE = 'check_violation', TABLE = 'topics', COLUMN = 'dimensions';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER check_topic_dimension_content
BEFORE INSERT OR UPDATE OF dimensions ON topics
FOR EACH ROW WHEN (NEW.dimensions IS NOT NULL)
EXECUTE FUNCTION check_topic_dimension_content();
