-- Search confirmed full titles without losing the title/author pairing in editions.
-- STORED computes keys for existing rows and refreshes them on future writes.
CREATE FUNCTION external_book_edition_titles(items jsonb) RETURNS text[]
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    SELECT ARRAY(
        SELECT DISTINCT lower(btrim(regexp_replace(item->'book'->>'title', '[[:space:]]+', ' ', 'g')))
        FROM jsonb_array_elements(items) AS item
        WHERE item->'book'->>'source' IN ('Google Books', 'Open Library')
          AND btrim(item->'book'->>'source_id') <> ''
          AND btrim(item->'book'->>'title') <> ''
        ORDER BY 1
    )
$$;

ALTER TABLE external_book_knowledge ADD COLUMN edition_titles text[]
    GENERATED ALWAYS AS (external_book_edition_titles(editions)) STORED;
CREATE INDEX external_book_edition_titles_idx ON external_book_knowledge USING gin (edition_titles);
