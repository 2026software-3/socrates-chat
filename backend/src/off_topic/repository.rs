use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct DetectionContext {
    pub conversation_id: Uuid,
    pub turn_number: i32,
    pub message_id: Uuid,
    pub context_version: i64,
}

#[derive(Debug, Clone)]
pub struct DatabaseDetectionTicket {
    pub context: DetectionContext,
    pub request_id: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseCommitStatus {
    Applied,
    Stale,
}

#[derive(Debug, Clone, Default)]
pub struct DatabaseStatistics {
    pub total_turns: i64,
    pub total_records: i64,
    pub checked_count: i64,
    pub on_topic_count: i64,
    pub off_topic_count: i64,
    pub pending_count: i64,
    pub unavailable_count: i64,
    pub disabled_count: i64,
}

impl DatabaseStatistics {
    pub fn off_topic_rate(&self) -> Option<f64> {
        if self.checked_count == 0 {
            None
        } else {
            Some(self.off_topic_count as f64 / self.checked_count as f64)
        }
    }
}

#[derive(Debug)]
pub enum RepositoryError {
    Database(sqlx::Error),
    InvalidTurnNumber,
    InvalidContextVersion,
    InvalidThreshold,
    InvalidProbability,
    InvalidMetadata,
    ConversationNotFound,
}

impl std::fmt::Display for RepositoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::Database(_) => "Database operation failed",
            Self::InvalidTurnNumber => "Invalid turn number",
            Self::InvalidContextVersion => "Invalid context version",
            Self::InvalidThreshold => "Invalid threshold",
            Self::InvalidProbability => "Invalid probability",
            Self::InvalidMetadata => "Invalid detection metadata",
            Self::ConversationNotFound => "Conversation not found",
        };

        write!(f, "{message}")
    }
}

impl std::error::Error for RepositoryError {}

impl From<sqlx::Error> for RepositoryError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

#[derive(Clone)]
pub struct OffTopicRepository {
    pool: PgPool,
}

impl OffTopicRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    // Establish a new detection job only if the captured
    // conversation context is still current.
    pub async fn begin_detection(
        &self,
        context: &DetectionContext,
        threshold: f64,
        model: &str,
        instructions_version: &str,
    ) -> Result<Option<DatabaseDetectionTicket>, RepositoryError> {
        if context.turn_number < 1 {
            return Err(RepositoryError::InvalidTurnNumber);
        }

        if context.context_version < 1 {
            return Err(RepositoryError::InvalidContextVersion);
        }

        if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
            return Err(RepositoryError::InvalidThreshold);
        }

        if model.trim().is_empty() || instructions_version.trim().is_empty() {
            return Err(RepositoryError::InvalidMetadata);
        }

        let request_id = Uuid::new_v4();
        let mut tx = self.pool.begin().await?;

        let locked = sqlx::query_scalar::<_, Uuid>(
            r#"
            SELECT id
            FROM conversations
            WHERE id = $1
            FOR UPDATE
            "#,
        )
        .bind(context.conversation_id)
        .fetch_optional(&mut *tx)
        .await?;

        if locked.is_none() {
            tx.rollback().await?;
            return Ok(None);
        }

        let result = sqlx::query(
            r#"
            INSERT INTO off_topic_detections (
                conversation_id,
                turn_number,
                message_id,
                request_id,
                status,
                probability,
                threshold,
                model,
                instructions_version,
                context_version
            )
            SELECT
                c.id,
                $2,
                m.id,
                $4,
                'pending',
                NULL,
                $5,
                $6,
                $7,
                $8
            FROM conversations c
            JOIN messages m
                ON m.conversation_id = c.id
            WHERE c.id = $1
              AND c.turn_count = $2
              AND m.id = $3
              AND c.context_version = $8
              AND c.status IN ('active', 'ended')
              AND m.role = 'student'
              AND m.rewind_turn_count = $2
              AND NOT EXISTS (
                  SELECT 1
                  FROM messages newer
                  WHERE newer.conversation_id = c.id
                    AND newer.seq > m.seq
                    AND newer.role = 'student'
              )
            ON CONFLICT (conversation_id, turn_number)
            DO UPDATE SET
                message_id = EXCLUDED.message_id,
                request_id = EXCLUDED.request_id,
                status = 'pending',
                probability = NULL,
                threshold = EXCLUDED.threshold,
                model = EXCLUDED.model,
                instructions_version =
                    EXCLUDED.instructions_version,
                context_version = EXCLUDED.context_version,
                updated_at = now()
            "#,
        )
        .bind(context.conversation_id)
        .bind(context.turn_number)
        .bind(context.message_id)
        .bind(request_id)
        .bind(threshold)
        .bind(model)
        .bind(instructions_version)
        .bind(context.context_version)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        if result.rows_affected() == 0 {
            return Ok(None);
        }

        Ok(Some(DatabaseDetectionTicket {
            context: context.clone(),
            request_id,
        }))
    }

    // Commit a valid API probability.
    // Classification uses the threshold stored in PostgreSQL.
    pub async fn commit_probability(
        &self,
        ticket: &DatabaseDetectionTicket,
        probability: f64,
    ) -> Result<DatabaseCommitStatus, RepositoryError> {
        if !probability.is_finite() || !(0.0..=1.0).contains(&probability) {
            return Err(RepositoryError::InvalidProbability);
        }

        self.finish_detection(ticket, "checked", Some(probability))
            .await
    }

    pub async fn mark_unavailable(
        &self,
        ticket: &DatabaseDetectionTicket,
    ) -> Result<DatabaseCommitStatus, RepositoryError> {
        self.finish_detection(ticket, "unavailable", None).await
    }

    pub async fn mark_disabled(
        &self,
        ticket: &DatabaseDetectionTicket,
    ) -> Result<DatabaseCommitStatus, RepositoryError> {
        self.finish_detection(ticket, "disabled", None).await
    }

    async fn finish_detection(
        &self,
        ticket: &DatabaseDetectionTicket,
        outcome: &str,
        probability: Option<f64>,
    ) -> Result<DatabaseCommitStatus, RepositoryError> {
        let context = &ticket.context;
        let mut tx = self.pool.begin().await?;

        let locked = sqlx::query_scalar::<_, Uuid>(
            r#"
            SELECT id
            FROM conversations
            WHERE id = $1
            FOR UPDATE
            "#,
        )
        .bind(context.conversation_id)
        .fetch_optional(&mut *tx)
        .await?;

        if locked.is_none() {
            tx.rollback().await?;
            return Ok(DatabaseCommitStatus::Stale);
        }

        let result = sqlx::query(
            r#"
            UPDATE off_topic_detections AS d
            SET
                status = CASE
                    WHEN $6 = 'checked' THEN
                        CASE
                            WHEN $7 >= d.threshold
                                THEN 'off_topic'
                            ELSE 'on_topic'
                        END
                    ELSE $6
                END,
                probability = $7,
                updated_at = now()
            FROM conversations AS c
            WHERE d.conversation_id = c.id
              AND d.conversation_id = $1
              AND d.turn_number = $2
              AND d.message_id = $3
              AND d.request_id = $4
              AND d.context_version = $5
              AND d.status = 'pending'
            "#,
        )
        .bind(context.conversation_id)
        .bind(context.turn_number)
        .bind(context.message_id)
        .bind(ticket.request_id)
        .bind(context.context_version)
        .bind(outcome)
        .bind(probability)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        if result.rows_affected() == 1 {
            Ok(DatabaseCommitStatus::Applied)
        } else {
            Ok(DatabaseCommitStatus::Stale)
        }
    }

    // Call inside the same transaction that advances
    // the conversation context version.
    pub async fn cleanup_stale_pending(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        conversation_id: Uuid,
    ) -> Result<u64, RepositoryError> {
        let result = sqlx::query(
            r#"
            UPDATE off_topic_detections AS d
            SET
                status = 'unavailable',
                probability = NULL,
                updated_at = now()
            FROM conversations AS c
            WHERE d.conversation_id = c.id
              AND c.id = $1
              AND d.status = 'pending'
              AND d.context_version < c.context_version
            "#,
        )
        .bind(conversation_id)
        .execute(&mut **tx)
        .await?;

        Ok(result.rows_affected())
    }

    // Call inside the existing conversation rewind transaction.
    // The caller must already hold the conversation row lock.
    pub async fn invalidate_from_turn(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        conversation_id: Uuid,
        turn_number: i32,
    ) -> Result<u64, RepositoryError> {
        if turn_number < 1 {
            return Err(RepositoryError::InvalidTurnNumber);
        }

        let result = sqlx::query(
            r#"
            DELETE FROM off_topic_detections
            WHERE conversation_id = $1
              AND turn_number >= $2
            "#,
        )
        .bind(conversation_id)
        .bind(turn_number)
        .execute(&mut **tx)
        .await?;

        Ok(result.rows_affected())
    }

    pub async fn statistics(
        &self,
        conversation_id: Uuid,
    ) -> Result<DatabaseStatistics, RepositoryError> {
        // Lazy recovery: abandoned jobs are not counted as off-topic.
        sqlx::query("UPDATE off_topic_detections SET status='unavailable', updated_at=now() WHERE conversation_id=$1 AND status='pending' AND updated_at < now() - interval '5 minutes'")
            .bind(conversation_id).execute(&self.pool).await?;
        let row = sqlx::query(
            r#"
            SELECT
                c.turn_count::bigint AS total_turns,

                COUNT(d.request_id) AS total_records,

                COUNT(d.request_id) FILTER (
                    WHERE d.status IN ('on_topic', 'off_topic')
                ) AS checked_count,

                COUNT(d.request_id) FILTER (
                    WHERE d.status = 'on_topic'
                ) AS on_topic_count,

                COUNT(d.request_id) FILTER (
                    WHERE d.status = 'off_topic'
                ) AS off_topic_count,

                COUNT(d.request_id) FILTER (
                    WHERE d.status = 'pending'
                ) AS pending_count,

                COUNT(d.request_id) FILTER (
                    WHERE d.status = 'unavailable'
                ) AS unavailable_count,

                COUNT(d.request_id) FILTER (
                    WHERE d.status = 'disabled'
                ) AS disabled_count

            FROM conversations c
            LEFT JOIN off_topic_detections d
                ON d.conversation_id = c.id
            WHERE c.id = $1
            GROUP BY c.id, c.turn_count
            "#,
        )
        .bind(conversation_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(RepositoryError::ConversationNotFound)?;

        Ok(DatabaseStatistics {
            total_turns: row.try_get("total_turns")?,
            total_records: row.try_get("total_records")?,
            checked_count: row.try_get("checked_count")?,
            on_topic_count: row.try_get("on_topic_count")?,
            off_topic_count: row.try_get("off_topic_count")?,
            pending_count: row.try_get("pending_count")?,
            unavailable_count: row.try_get("unavailable_count")?,
            disabled_count: row.try_get("disabled_count")?,
        })
    }
}
