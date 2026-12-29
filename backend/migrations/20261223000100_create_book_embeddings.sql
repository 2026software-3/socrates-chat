-- Only public catalog editions have persistent embeddings. Conversation vectors are transient.
CREATE TABLE book_embeddings (
    book_id uuid NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    model text NOT NULL,
    content_hash bytea NOT NULL CHECK (octet_length(content_hash) = 32),
    embedding real[] NOT NULL CHECK (array_ndims(embedding) = 1 AND cardinality(embedding) = 512),
    indexed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (book_id, model)
);
