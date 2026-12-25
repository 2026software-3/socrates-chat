-- Public, confirmed editions only. Independent of personal snapshots and TTL cleanup.
CREATE TABLE external_book_knowledge (
    title_key text NOT NULL CHECK (title_key <> ''),
    author_key text NOT NULL CHECK (author_key <> ''),
    verified_title_key text NOT NULL CHECK (verified_title_key <> ''),
    verified_author_key text NOT NULL CHECK (verified_author_key <> ''),
    language text NOT NULL CHECK (language IN ('zh-TW', 'en', 'es')),
    name jsonb NOT NULL CHECK (jsonb_typeof(name) = 'object'),
    editions jsonb NOT NULL CHECK (jsonb_typeof(editions) = 'array' AND jsonb_array_length(editions) > 0),
    identities text[] NOT NULL CHECK (cardinality(identities) > 0),
    conflicted boolean NOT NULL DEFAULT false,
    verified_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (title_key, author_key, language)
);

CREATE INDEX external_book_verified_name_idx
    ON external_book_knowledge (verified_title_key, verified_author_key, language);
