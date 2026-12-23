-- 離題檢查的結果，一則學生訊息一筆。只記判斷結果，不含訊息內容。
CREATE TABLE off_topic_detections (
    message_id uuid PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    conversation_id uuid NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    status text NOT NULL CHECK (status IN ('on_topic', 'off_topic', 'unavailable')),
    probability double precision CHECK (probability BETWEEN 0 AND 1),
    threshold double precision NOT NULL CHECK (threshold > 0 AND threshold <= 1),
    model text,
    instructions_version text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((status = 'unavailable') = (probability IS NULL))
);

CREATE INDEX off_topic_detections_conversation_idx ON off_topic_detections (conversation_id);
