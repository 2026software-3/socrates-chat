-- Opt-in for new conversations only; no historical data is rewritten.
CREATE TABLE exploration_states (
 conversation_id uuid PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
 mode text NOT NULL CHECK (mode = 'shadow'),
 rule_version text NOT NULL, parameter_version text NOT NULL, prompt_version text NOT NULL,
 revision bigint NOT NULL DEFAULT 0 CHECK (revision >= 0),
 state jsonb NOT NULL CHECK (jsonb_typeof(state) = 'object'),
 updated_at timestamptz NOT NULL DEFAULT now()
);
-- Sensitive, immutable turn ledger. Never expose raw batches in admin pages or logs.
CREATE TABLE exploration_evaluations (
 conversation_id uuid NOT NULL REFERENCES exploration_states(conversation_id) ON DELETE CASCADE,
 student_message_id uuid NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 ai_message_id uuid NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 rule_version text NOT NULL, revision bigint NOT NULL,
 accepted boolean NOT NULL, reason text NOT NULL, batch jsonb, evaluation jsonb,
 created_at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY (conversation_id, student_message_id, rule_version)
);
CREATE INDEX exploration_evaluations_replay ON exploration_evaluations(conversation_id, revision);
