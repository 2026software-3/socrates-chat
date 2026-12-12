//! Advisory statistics only; no changes to teaching prompts or reply generation.
use crate::{
    AppState,
    off_topic::{
        config::DetectorConfig,
        repository::{
            DatabaseDetectionTicket, DetectionContext, OffTopicRepository, RepositoryError,
        },
    },
};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

/// Called while the existing student-message transaction holds the conversation lock.
pub(crate) async fn advance_context(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    turn: i32,
    message: Uuid,
) -> Result<Option<DetectionContext>, sqlx::Error> {
    let enabled = std::env::var("OFF_TOPIC_DETECTION_ENABLED").as_deref() == Ok("1");
    reserve_isolated(tx, id, turn, message, enabled).await
}

async fn reserve_isolated(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    turn: i32,
    message: Uuid,
    enabled: bool,
) -> Result<Option<DetectionContext>, sqlx::Error> {
    use sqlx::Acquire;
    let mut savepoint = tx.begin().await?;
    match reserve_detection(&mut savepoint, id, turn, message, enabled).await {
        Ok(context) => {
            savepoint.commit().await?;
            Ok(context)
        }
        Err(_) => {
            savepoint.rollback().await?;
            tracing::warn!("off-topic reservation failed");
            Ok(None)
        }
    }
}

async fn reserve_detection(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    turn: i32,
    message: Uuid,
    enabled: bool,
) -> Result<Option<DetectionContext>, sqlx::Error> {
    let version: i64 = sqlx::query_scalar(
        "UPDATE conversations SET context_version = context_version + 1 WHERE id = $1 RETURNING context_version",
    ).bind(id).fetch_one(&mut **tx).await?;
    sqlx::query(
        "DELETE FROM off_topic_detections WHERE conversation_id = $1 AND turn_number >= $2",
    )
    .bind(id)
    .bind(turn)
    .execute(&mut **tx)
    .await?;
    // Reserve the job before committing the student message. Later turns must
    // not invalidate this reservation; same-turn edits delete it above.
    if enabled {
        let config = DetectorConfig::default();
        sqlx::query(
            "INSERT INTO off_topic_detections
             (conversation_id, turn_number, message_id, status, threshold, model, instructions_version, context_version)
             VALUES ($1, $2, $3, 'pending', $4, $5, 'v2', $6)",
        )
        .bind(id).bind(turn).bind(message).bind(config.threshold).bind(&config.model).bind(version)
        .execute(&mut **tx).await?;
    }
    Ok(enabled.then_some(DetectionContext {
        conversation_id: id,
        turn_number: turn,
        message_id: message,
        context_version: version,
    }))
}

pub(crate) fn spawn(state: &AppState, context: Option<DetectionContext>) {
    let Some(context) = context else {
        return;
    };
    // Explicit rollout opt-in: no additional paid calls by default.
    if std::env::var("OFF_TOPIC_DETECTION_ENABLED").as_deref() != Ok("1") {
        return;
    }
    let state = state.clone();
    tokio::spawn(crate::telemetry::inherit_trace(async move {
        if evaluate(&state, &context).await.is_err() {
            tracing::warn!("off-topic statistics operation failed");
        }
    }));
}

async fn evaluate(state: &AppState, context: &DetectionContext) -> Result<(), RepositoryError> {
    evaluate_with(
        &state.pool,
        context,
        |classroom, topic, question, answer| async move {
            match classroom {
                Some(classroom) => {
                    state
                        .off_topic_probability(classroom, topic, question, answer)
                        .await
                }
                None => None,
            }
        },
    )
    .await
}

async fn evaluate_with<F, Fut>(
    pool: &sqlx::PgPool,
    context: &DetectionContext,
    detect: F,
) -> Result<(), RepositoryError>
where
    F: FnOnce(Option<Uuid>, String, String, String) -> Fut,
    Fut: std::future::Future<Output = Option<f64>>,
{
    // Snapshot the same version and anchor; aggregate all student messages in this turn.
    let snapshot: Option<(Option<Uuid>, String, String, String, Uuid)> = sqlx::query_as(
        "SELECT c.classroom_id, concat_ws('\n', c.title, c.description),
           COALESCE((SELECT CASE WHEN q.heard_chars IS NULL THEN q.content ELSE left(q.content, q.heard_chars) END
             FROM messages q WHERE q.conversation_id = c.id AND q.role = 'ai'
             AND q.heard_chars IS DISTINCT FROM 0 AND q.seq < (
                 SELECT min(s.seq) FROM messages s WHERE s.conversation_id = c.id AND s.role = 'student' AND s.rewind_turn_count = $2
             ) ORDER BY q.seq DESC LIMIT 1), c.title),
           COALESCE((SELECT string_agg(s.content, E'\n' ORDER BY s.seq) FROM messages s
             WHERE s.conversation_id = c.id AND s.role = 'student' AND s.rewind_turn_count = $2 AND s.seq <= m.seq), ''), d.request_id
         FROM conversations c JOIN messages m ON m.conversation_id = c.id
         JOIN off_topic_detections d ON d.conversation_id = c.id AND d.message_id = m.id
         WHERE c.id = $1 AND d.turn_number = $2 AND m.id = $3
           AND d.context_version = $4 AND d.status = 'pending' ",
    ).bind(context.conversation_id).bind(context.turn_number).bind(context.message_id).bind(context.context_version)
        .fetch_optional(pool).await?;
    let Some((classroom, topic, question, answer, request_id)) = snapshot else {
        return Ok(());
    };
    let repository = OffTopicRepository::new(pool.clone());
    let ticket = DatabaseDetectionTicket {
        context: context.clone(),
        request_id,
    };
    let probability = detect(classroom, topic, question, answer).await;
    match probability {
        Some(p) => {
            repository.commit_probability(&ticket, p).await?;
        }
        None => {
            repository.mark_unavailable(&ticket).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::off_topic::repository::DatabaseCommitStatus;
    use sqlx::PgPool;

    async fn conversation(pool: &PgPool) -> Uuid {
        let user: Uuid = sqlx::query_scalar("INSERT INTO users(email) VALUES ($1) RETURNING id")
            .bind(format!("{}@example.test", Uuid::new_v4()))
            .fetch_one(pool)
            .await
            .unwrap();
        sqlx::query_scalar(
            "INSERT INTO conversations(user_id,title) VALUES ($1,'Synthetic topic') RETURNING id",
        )
        .bind(user)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    async fn reserve(pool: &PgPool, id: Uuid, turn: i32) -> DatabaseDetectionTicket {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("UPDATE conversations SET turn_count=$2 WHERE id=$1")
            .bind(id)
            .bind(turn)
            .execute(&mut *tx)
            .await
            .unwrap();
        let message: Uuid = sqlx::query_scalar("INSERT INTO messages(conversation_id,role,content,rewind_stage,rewind_converge_ready,rewind_covered_dimensions,rewind_turn_count) VALUES ($1,'student','Synthetic answer',1,false,ARRAY[]::text[],$2) RETURNING id")
            .bind(id).bind(turn).fetch_one(&mut *tx).await.unwrap();
        let context = reserve_isolated(&mut tx, id, turn, message, true)
            .await
            .unwrap()
            .unwrap();
        let request_id = sqlx::query_scalar("SELECT request_id FROM off_topic_detections WHERE conversation_id=$1 AND turn_number=$2")
            .bind(id).bind(turn).fetch_one(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        DatabaseDetectionTicket {
            context,
            request_id,
        }
    }

    #[sqlx::test]
    async fn independent_turns_and_duplicate_completion(pool: PgPool) {
        let id = conversation(&pool).await;
        let a = reserve(&pool, id, 1).await;
        let b = reserve(&pool, id, 2).await;
        let repo = OffTopicRepository::new(pool);
        assert_eq!(
            repo.commit_probability(&b, 0.1).await.unwrap(),
            DatabaseCommitStatus::Applied
        );
        assert_eq!(
            repo.commit_probability(&a, 0.9).await.unwrap(),
            DatabaseCommitStatus::Applied
        );
        assert_eq!(
            repo.commit_probability(&a, 0.1).await.unwrap(),
            DatabaseCommitStatus::Stale
        );
        let stats = repo.statistics(id).await.unwrap();
        assert_eq!(
            (
                stats.checked_count,
                stats.off_topic_count,
                stats.on_topic_count
            ),
            (2, 1, 1)
        );
    }

    #[sqlx::test]
    async fn replacement_and_rewind_invalidation(pool: PgPool) {
        let id = conversation(&pool).await;
        let a = reserve(&pool, id, 1).await;
        let b = reserve(&pool, id, 2).await;
        let replacement = reserve(&pool, id, 2).await;
        let repo = OffTopicRepository::new(pool.clone());
        assert_eq!(
            repo.commit_probability(&b, 0.9).await.unwrap(),
            DatabaseCommitStatus::Stale
        );
        repo.commit_probability(&a, 0.9).await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("UPDATE conversations SET context_version=context_version+1 WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .unwrap();
        OffTopicRepository::invalidate_from_turn(&mut tx, id, 2)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(
            repo.commit_probability(&replacement, 0.9).await.unwrap(),
            DatabaseCommitStatus::Stale
        );
        assert_eq!(repo.statistics(id).await.unwrap().off_topic_count, 1);
    }

    #[sqlx::test]
    async fn reservation_failure_preserves_outer_transaction(pool: PgPool) {
        let id = conversation(&pool).await;
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("UPDATE conversations SET turn_count=1 WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .unwrap();
        assert!(
            reserve_isolated(&mut tx, id, 1, Uuid::new_v4(), true)
                .await
                .unwrap()
                .is_none()
        );
        tx.commit().await.unwrap();
        let count: i32 = sqlx::query_scalar("SELECT turn_count FROM conversations WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[sqlx::test]
    async fn unavailable_isolation_and_cascade(pool: PgPool) {
        let id = conversation(&pool).await;
        let other = conversation(&pool).await;
        let a = reserve(&pool, id, 1).await;
        let b = reserve(&pool, other, 1).await;
        let repo = OffTopicRepository::new(pool.clone());
        repo.mark_unavailable(&a).await.unwrap();
        repo.commit_probability(&b, 0.9).await.unwrap();
        let stats = repo.statistics(id).await.unwrap();
        assert_eq!(
            (
                stats.checked_count,
                stats.off_topic_count,
                stats.unavailable_count
            ),
            (0, 0, 1)
        );
        sqlx::query("DELETE FROM conversations WHERE id=$1")
            .bind(other)
            .execute(&pool)
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM off_topic_detections WHERE conversation_id=$1",
        )
        .bind(other)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 0);
    }

    #[sqlx::test]
    async fn worker_snapshot_and_expired_pending(pool: PgPool) {
        let id = conversation(&pool).await;
        let first = reserve(&pool, id, 1).await;
        evaluate_with(
            &pool,
            &first.context,
            |classroom, topic, question, answer| async move {
                assert!(classroom.is_none());
                assert!(topic.contains("Synthetic topic"));
                assert_eq!(question, "Synthetic topic");
                assert_eq!(answer, "Synthetic answer");
                Some(0.9)
            },
        )
        .await
        .unwrap();
        let second = reserve(&pool, id, 2).await;
        sqlx::query("UPDATE off_topic_detections SET updated_at=now()-interval '6 minutes' WHERE request_id=$1")
            .bind(second.request_id).execute(&pool).await.unwrap();
        let repo = OffTopicRepository::new(pool.clone());
        let stats = repo.statistics(id).await.unwrap();
        assert_eq!(
            (
                stats.off_topic_count,
                stats.pending_count,
                stats.unavailable_count
            ),
            (1, 0, 1)
        );
        assert_eq!(
            repo.commit_probability(&second, 0.9).await.unwrap(),
            DatabaseCommitStatus::Stale
        );
        evaluate_with(&pool, &second.context, |_, _, _, _| async {
            panic!("expired job must not call provider")
        })
        .await
        .unwrap();
    }
}
