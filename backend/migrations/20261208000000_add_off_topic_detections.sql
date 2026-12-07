
-- Off-topic detection persistence and per-turn request identity.

-- Ensure that a detection cannot reference a message
-- belonging to another conversation.
ALTER TABLE messages
    ADD CONSTRAINT messages_conversation_message_uniq
    UNIQUE (conversation_id, id);

CREATE TABLE off_topic_detections (
    conversation_id uuid NOT NULL
        REFERENCES conversations (id)
        ON DELETE CASCADE,

    turn_number integer NOT NULL
        CHECK (turn_number >= 1),

    message_id uuid NOT NULL,

    request_id uuid NOT NULL
        DEFAULT gen_random_uuid(),

    status text NOT NULL DEFAULT 'pending'
        CHECK (
            status IN (
                'pending',
                'on_topic',
                'off_topic',
                'unavailable',
                'disabled'
            )
        ),

    probability double precision,

    threshold double precision NOT NULL
        CHECK (threshold BETWEEN 0.0 AND 1.0),

    model text NOT NULL
        CHECK (char_length(btrim(model)) > 0),

    instructions_version text NOT NULL
        CHECK (
            char_length(btrim(instructions_version)) > 0
        ),

    created_at timestamptz NOT NULL DEFAULT now(),

    updated_at timestamptz NOT NULL DEFAULT now(),

    CONSTRAINT off_topic_detections_pk
        PRIMARY KEY (conversation_id, turn_number),

    CONSTRAINT off_topic_detections_request_uniq
        UNIQUE (request_id),

    CONSTRAINT off_topic_detections_message_fk
        FOREIGN KEY (conversation_id, message_id)
        REFERENCES messages (conversation_id, id)
        ON DELETE CASCADE,

    CONSTRAINT off_topic_detections_probability_range
        CHECK (
            probability IS NULL
            OR probability BETWEEN 0.0 AND 1.0
        ),

    CONSTRAINT off_topic_detections_status_shape
        CHECK (
            (
                status = 'off_topic'
                AND probability IS NOT NULL
                AND probability >= threshold
            )
            OR
            (
                status = 'on_topic'
                AND probability IS NOT NULL
                AND probability < threshold
            )
            OR
            (
                status IN (
                    'pending',
                    'unavailable',
                    'disabled'
                )
                AND probability IS NULL
            )
        )
);

-- Support foreign-key cascading deletes.
CREATE INDEX off_topic_detections_message_idx
    ON off_topic_detections (
        conversation_id,
        message_id
    );

-- Support counting off-topic turns per conversation.
CREATE INDEX off_topic_detections_count_idx
    ON off_topic_detections (conversation_id)
    WHERE status = 'off_topic';

-- 1. Add the current context version to conversations.

ALTER TABLE conversations
ADD COLUMN context_version bigint NOT NULL DEFAULT 1;

ALTER TABLE conversations
ADD CONSTRAINT conversations_context_version_positive
CHECK (context_version >= 1);

-- 2. Add the captured context version to detection records.

ALTER TABLE off_topic_detections
ADD COLUMN context_version bigint NOT NULL DEFAULT 1;

ALTER TABLE off_topic_detections
ADD CONSTRAINT off_topic_detections_context_version_positive
CHECK (context_version >= 1);

-- 3. Require new detection jobs to provide a context version.

ALTER TABLE off_topic_detections
ALTER COLUMN context_version DROP DEFAULT;

-- 4. Document the meaning of both columns.

COMMENT ON COLUMN conversations.context_version IS
    'Monotonically increasing conversation context version.';

COMMENT ON COLUMN off_topic_detections.context_version IS
    'Conversation context version captured when detection begins.';