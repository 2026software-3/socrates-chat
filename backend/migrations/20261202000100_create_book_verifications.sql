-- Shared public bibliographic identities, independent of students and teacher catalog membership.
CREATE TABLE book_verifications (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    proposal_title text NOT NULL CHECK (char_length(proposal_title) BETWEEN 1 AND 240),
    proposal_author text NOT NULL CHECK (char_length(proposal_author) BETWEEN 1 AND 120),
    title_key text NOT NULL,
    author_key text NOT NULL,
    language text NOT NULL CHECK (language IN ('zh-TW', 'en', 'es')),
    rules_version text NOT NULL,
    web_verified boolean NOT NULL,
    status text NOT NULL CHECK (status IN ('unconfirmed', 'name_confirmed', 'confirmed', 'conflict', 'source_failed')),
    name jsonb,
    editions jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(editions) = 'array'),
    identities text[] NOT NULL DEFAULT '{}',
    checked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz NOT NULL,
    CHECK (expires_at > checked_at),
    CHECK (status <> 'confirmed' OR (name IS NOT NULL AND jsonb_array_length(editions) > 0)),
    UNIQUE (title_key, author_key, language, rules_version, web_verified)
);

CREATE INDEX book_verifications_expiry_idx ON book_verifications (expires_at);
