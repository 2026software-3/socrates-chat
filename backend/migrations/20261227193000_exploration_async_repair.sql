-- R3 is opt-in at conversation creation. Existing sessions retain their policy.
ALTER TABLE exploration_states ADD COLUMN repair_enabled boolean NOT NULL DEFAULT false;

-- Conversation lock serializes insertion. Keep the original failure separate from
-- the single final evaluation. Never replay the generated assistant text.
CREATE TABLE exploration_repair_jobs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    conversation_id uuid NOT NULL REFERENCES exploration_states(conversation_id) ON DELETE CASCADE,
    student_message_id uuid NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    ai_message_id uuid NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    base_revision bigint NOT NULL CHECK (base_revision >= 0),
    initial_reason text NOT NULL,
    original_batch jsonb,
    attempted boolean NOT NULL DEFAULT false,
    lease uuid,
    lease_until timestamptz,
    outcome text CHECK (outcome IN ('applied','rejected','cancelled','obsolete')),
    created_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    UNIQUE (conversation_id, student_message_id),
    CHECK ((lease IS NULL) = (lease_until IS NULL)),
    CHECK ((finished_at IS NULL) = (outcome IS NULL))
);
CREATE INDEX exploration_repair_head ON exploration_repair_jobs (conversation_id,id)
    WHERE outcome IS NULL;
CREATE INDEX exploration_repair_ready ON exploration_repair_jobs (id)
    WHERE outcome IS NULL;
