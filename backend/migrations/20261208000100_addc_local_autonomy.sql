-- Preserve all existing shadow/legacy data and parameter snapshots.
ALTER TABLE exploration_states DROP CONSTRAINT exploration_states_mode_check;
ALTER TABLE exploration_states ADD CONSTRAINT exploration_states_mode_check CHECK (mode IN ('shadow','local_active'));
ALTER TABLE exploration_evaluations ADD COLUMN debug jsonb;
CREATE TABLE exploration_call_traces (
 id uuid PRIMARY KEY, conversation_id uuid NOT NULL REFERENCES exploration_states(conversation_id) ON DELETE CASCADE,
 student_message_id uuid NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 outcome text NOT NULL, measurements jsonb NOT NULL, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX exploration_call_traces_conversation ON exploration_call_traces(conversation_id, created_at);
