-- Transient recommendation lookups only. No user IDs, queries, or decisions.
CREATE TABLE google_book_cache (
    kind text NOT NULL CHECK (kind IN ('search', 'detail')),
    lookup_hash bytea NOT NULL CHECK (octet_length(lookup_hash) = 32),
    payload jsonb NOT NULL,
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (kind, lookup_hash)
);
CREATE INDEX google_book_cache_expiry_idx ON google_book_cache (expires_at);
