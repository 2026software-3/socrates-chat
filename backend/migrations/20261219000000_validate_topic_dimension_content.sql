-- Keep the original deployed migration unchanged. Validate the complete shape
-- consumed by the topic editor and radar scoring, including fallback texts.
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

ALTER TABLE topics ADD CONSTRAINT topic_dimension_content_complete
    CHECK (dimensions IS NULL OR topic_dimension_content_valid(dimensions));
