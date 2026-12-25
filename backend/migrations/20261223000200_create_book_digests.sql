-- Public descriptions only. Each row is reusable across students and classrooms.
CREATE TABLE book_digests (
    book_id uuid PRIMARY KEY REFERENCES books(id) ON DELETE CASCADE,
    model text NOT NULL,
    prompt_version text NOT NULL,
    content_hash bytea NOT NULL CHECK (octet_length(content_hash) = 32),
    digest jsonb NOT NULL CHECK (jsonb_typeof(digest) = 'object'),
    prepared_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
