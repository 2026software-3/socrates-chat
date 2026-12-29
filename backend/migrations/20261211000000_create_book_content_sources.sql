-- Public book descriptions are durable data, independent of expiring identity checks.
CREATE TABLE book_content_sources (
    content_key text NOT NULL CHECK (length(content_key) = 64),
    language text NOT NULL CHECK (language IN ('zh-TW', 'en', 'es')),
    book_title text NOT NULL,
    book_authors text,
    pages jsonb NOT NULL CHECK (
        jsonb_typeof(pages) = 'array' AND jsonb_array_length(pages) BETWEEN 1 AND 5
    ),
    retrieved_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (content_key, language)
);
