//! Off-topic detection, statistics, and pre-reply guard.
use crate::{
    AppState,
    off_topic::{
        config::DetectorConfig,
        repository::{
            DatabaseCommitStatus, DatabaseDetectionTicket, DetectionContext, OffTopicRepository,
            RepositoryError,
        },
    },
};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardDecision {
    Allow,
    Block,
    Stale,
}
fn detection_enabled(state: &AppState) -> bool {
    state.off_topic_provider.is_some()
        || std::env::var("OFF_TOPIC_DETECTION_ENABLED").as_deref() == Ok("1")
}
/// Called while the existing student-message transaction holds the conversation lock.
pub(crate) async fn advance_context(
    state: &AppState,
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    turn: i32,
    message: Uuid,
) -> Result<Option<DetectionContext>, sqlx::Error> {
    reserve_isolated(tx, id, turn, message, detection_enabled(state)).await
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
/// Evaluate the reserved detection before calling the teaching LLM.
/// Fail open when detection is disabled or unavailable.
pub(crate) async fn check_before_reply(
    state: &AppState,
    context: Option<DetectionContext>,
) -> bool {
    if !detection_enabled(state) {
        return false;
    }
    let Some(context) = context else {
        return false;
    };

    match evaluate(state, &context).await {
        Ok(is_off_topic) => is_off_topic,
        Err(_) => {
            tracing::warn!("off-topic guard evaluation failed");
            false
        }
    }
}
/// Resolve the detection reserved for the current student message.
pub(crate) async fn check_current_message(
    state: &AppState,
    conversation_id: Uuid,
    message_id: Uuid,
    owner: Option<chrono::DateTime<chrono::Utc>>,
) -> GuardDecision {
    let enabled = detection_enabled(state);

    let current: Result<Option<i64>, sqlx::Error> = sqlx::query_scalar(
        "SELECT c.context_version
             FROM conversations c
             WHERE c.id = $1
               AND c.status = 'active'
               AND c.generating_since = $3
               AND $2 = (
                   SELECT m.id
                   FROM messages m
                   WHERE m.conversation_id = c.id
                     AND m.heard_chars IS DISTINCT FROM 0
                   ORDER BY m.seq DESC
                   LIMIT 1
               )",
    )
    .bind(conversation_id)
    .bind(message_id)
    .bind(owner)
    .fetch_optional(&state.pool)
    .await;

    let version = match current {
        Ok(Some(version)) => version,
        Ok(None) => return GuardDecision::Stale,
        Err(_) => {
            tracing::warn!("off-topic context lookup failed");
            return GuardDecision::Stale;
        }
    };

    if !enabled {
        return GuardDecision::Allow;
    }

    let result: Result<Option<(i32, String)>, sqlx::Error> = sqlx::query_as(
        "SELECT turn_number, status
             FROM off_topic_detections
             WHERE conversation_id = $1
               AND message_id = $2
               AND context_version = $3",
    )
    .bind(conversation_id)
    .bind(message_id)
    .bind(version)
    .fetch_optional(&state.pool)
    .await;

    match result {
        Ok(Some((_, status))) if status == "off_topic" => {}

        Ok(Some((turn_number, status))) if status == "pending" => {
            check_before_reply(
                state,
                Some(DetectionContext {
                    conversation_id,
                    turn_number,
                    message_id,
                    context_version: version,
                }),
            )
            .await;
        }

        Ok(_) => {}

        Err(_) => {
            tracing::warn!("off-topic guard lookup failed");
            return GuardDecision::Stale;
        }
    };

    // Read the committed decision, not the result of a competing evaluation.
    let current: Result<Option<Option<String>>, sqlx::Error> = sqlx::query_scalar(
        "SELECT d.status FROM conversations c
         LEFT JOIN off_topic_detections d ON d.conversation_id = c.id
           AND d.message_id = $2 AND d.context_version = $3
         WHERE c.id = $1 AND c.context_version = $3
           AND c.status = 'active' AND c.generating_since = $4
           AND $2 = (SELECT m.id FROM messages m WHERE m.conversation_id = c.id
             AND m.heard_chars IS DISTINCT FROM 0 ORDER BY m.seq DESC LIMIT 1)",
    )
    .bind(conversation_id)
    .bind(message_id)
    .bind(version)
    .bind(owner)
    .fetch_optional(&state.pool)
    .await;

    match current {
        Ok(Some(Some(status))) if status == "off_topic" => GuardDecision::Block,
        Ok(Some(_)) => GuardDecision::Allow,
        _ => GuardDecision::Stale,
    }
}
/// Return messages that must not be included in teaching LLM history.
/// Count teaching turns without consuming a turn for blocked answers.
pub(crate) async fn effective_turn_count<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    conversation_id: Uuid,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT GREATEST(
             0,
             c.turn_count - (
                 SELECT count(DISTINCT s.rewind_turn_count)::integer
                 FROM messages warning
                 JOIN LATERAL (
                     SELECT student.rewind_turn_count
                     FROM messages student
                     WHERE student.conversation_id = c.id
                       AND student.role = 'student'
                       AND student.seq < warning.seq
                     ORDER BY student.seq DESC
                     LIMIT 1
                 ) s ON true
                 WHERE warning.conversation_id = c.id
                   AND warning.role = 'ai'
                   AND warning.rules_version = 'off-topic-guard-v1'
             )
         )
         FROM conversations c
         WHERE c.id = $1",
    )
    .bind(conversation_id)
    .fetch_one(executor)
    .await
}
pub(crate) async fn excluded_message_ids(
    pool: &sqlx::PgPool,
    conversation_id: Uuid,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT m.id
         FROM messages m
         WHERE m.conversation_id = $1
           AND (
               (
                   m.role = 'ai'
                   AND m.rules_version = 'off-topic-guard-v1'
               )
               OR
               (
                   m.role = 'student'
                   AND (
                       EXISTS (
                           SELECT 1
                           FROM off_topic_detections d
                           JOIN messages anchor
                             ON anchor.id = d.message_id
                            AND anchor.conversation_id = d.conversation_id
                           WHERE d.conversation_id = m.conversation_id
                             AND d.turn_number = m.rewind_turn_count
                             AND d.status = 'off_topic'
                             AND m.seq <= anchor.seq
                       )
                       OR EXISTS (
                           SELECT 1
                           FROM messages warning
                           JOIN LATERAL (
                               SELECT student.rewind_turn_count
                               FROM messages student
                               WHERE student.conversation_id =
                                     warning.conversation_id
                                 AND student.role = 'student'
                                 AND student.seq < warning.seq
                               ORDER BY student.seq DESC
                               LIMIT 1
                           ) blocked ON true
                           WHERE warning.conversation_id =
                                 m.conversation_id
                             AND warning.role = 'ai'
                             AND warning.rules_version =
                                 'off-topic-guard-v1'
                             AND blocked.rewind_turn_count =
                                 m.rewind_turn_count
                             AND m.seq < warning.seq
                       )
                   )
               )
           )",
    )
    .bind(conversation_id)
    .fetch_all(pool)
    .await
}
async fn evaluate(state: &AppState, context: &DetectionContext) -> Result<bool, RepositoryError> {
    evaluate_with(
        &state.pool,
        context,
        |classroom, topic, question, answer| async move {
            if let Some(provider) = &state.off_topic_provider {
                let input = crate::off_topic::provider::OffTopicInput {
                    topic,
                    question,
                    answer,
                };

                return provider
                    .detect(&input)
                    .await
                    .ok()
                    .map(|result| result.probability);
            }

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
) -> Result<bool, RepositoryError>
where
    F: FnOnce(Option<Uuid>, String, String, String) -> Fut,
    Fut: std::future::Future<Output = Option<f64>>,
{
    // Snapshot the same version and anchor; aggregate all student messages in this turn.
    let snapshot: Option<(Option<Uuid>, String, String, String, Uuid, f64)> = sqlx::query_as(
        "SELECT c.classroom_id, concat_ws('\n', c.title, c.description),
           COALESCE((SELECT CASE WHEN q.heard_chars IS NULL THEN q.content ELSE left(q.content, q.heard_chars) END
             FROM messages q WHERE q.conversation_id = c.id AND q.role = 'ai'
AND q.rules_version IS DISTINCT FROM 'off-topic-guard-v1'
             AND q.heard_chars IS DISTINCT FROM 0 AND q.seq < (
                 SELECT min(s.seq) FROM messages s WHERE s.conversation_id = c.id AND s.role = 'student' AND s.rewind_turn_count = $2
             ) ORDER BY q.seq DESC LIMIT 1), c.title),
           COALESCE((SELECT string_agg(s.content, E'\n' ORDER BY s.seq) FROM messages s
             WHERE s.conversation_id = c.id AND s.role = 'student' AND s.rewind_turn_count = $2 AND s.seq <= m.seq), ''), d.request_id, d.threshold
         FROM conversations c JOIN messages m ON m.conversation_id = c.id
         JOIN off_topic_detections d ON d.conversation_id = c.id AND d.message_id = m.id
         WHERE c.id = $1 AND d.turn_number = $2 AND m.id = $3
           AND d.context_version = $4 AND d.status = 'pending' ",
    ).bind(context.conversation_id).bind(context.turn_number).bind(context.message_id).bind(context.context_version)
        .fetch_optional(pool).await?;
    let Some((classroom, topic, question, answer, request_id, threshold)) = snapshot else {
        return Ok(false);
    };
    let repository = OffTopicRepository::new(pool.clone());
    let ticket = DatabaseDetectionTicket {
        context: context.clone(),
        request_id,
    };
    let probability = detect(classroom, topic, question, answer).await;
    match probability {
        Some(p) if p.is_finite() && (0.0..=1.0).contains(&p) => {
            let status = repository.commit_probability(&ticket, p).await?;
            Ok(status == DatabaseCommitStatus::Applied && p >= threshold)
        }
        _ => {
            repository.mark_unavailable(&ticket).await?;
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    async fn effective_turn_count_excludes_blocked_turns(pool: PgPool) {
        let id = conversation(&pool).await;

        assert_eq!(effective_turn_count(&pool, id).await.unwrap(), 0);

        // Turn 1: normal answer.
        reserve(&pool, id, 1).await;

        assert_eq!(effective_turn_count(&pool, id).await.unwrap(), 1);

        // Turn 2: blocked answer.
        reserve(&pool, id, 2).await;

        sqlx::query(
            "INSERT INTO messages
         (conversation_id, role, content, rules_version)
         VALUES ($1, 'ai', 'Synthetic warning', 'off-topic-guard-v1')",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();

        assert_eq!(effective_turn_count(&pool, id).await.unwrap(), 1);

        // Turn 3: another blocked answer.
        reserve(&pool, id, 3).await;

        sqlx::query(
            "INSERT INTO messages
         (conversation_id, role, content, rules_version)
         VALUES ($1, 'ai', 'Synthetic warning', 'off-topic-guard-v1')",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();

        assert_eq!(effective_turn_count(&pool, id).await.unwrap(), 1);

        // Turn 4: normal answer.
        reserve(&pool, id, 4).await;

        assert_eq!(effective_turn_count(&pool, id).await.unwrap(), 2);

        // Original turn count must remain unchanged.
        let actual: i32 = sqlx::query_scalar("SELECT turn_count FROM conversations WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();

        assert_eq!(actual, 4);
    }
    #[sqlx::test]
    async fn excluded_history_filters_detected_off_topic_answers(pool: PgPool) {
        let id = conversation(&pool).await;

        let normal = reserve(&pool, id, 1).await;
        let blocked = reserve(&pool, id, 2).await;

        let repo = OffTopicRepository::new(pool.clone());

        repo.commit_probability(&normal, 0.1).await.unwrap();

        repo.commit_probability(&blocked, 0.9).await.unwrap();

        let excluded = excluded_message_ids(&pool, id).await.unwrap();

        assert!(!excluded.contains(&normal.context.message_id));
        assert!(excluded.contains(&blocked.context.message_id));
        assert_eq!(excluded.len(), 1);
    }
    #[sqlx::test]
    async fn excluded_history_preserves_blocked_answers_without_detection(pool: PgPool) {
        let id = conversation(&pool).await;

        let normal = reserve(&pool, id, 1).await;
        let blocked = reserve(&pool, id, 2).await;

        let repo = OffTopicRepository::new(pool.clone());

        repo.commit_probability(&normal, 0.1).await.unwrap();

        repo.commit_probability(&blocked, 0.9).await.unwrap();

        let warning: Uuid = sqlx::query_scalar(
            "INSERT INTO messages (
             conversation_id,
             role,
             content,
             rules_version
         )
         VALUES (
             $1,
             'ai',
             'Synthetic off-topic warning',
             'off-topic-guard-v1'
         )
         RETURNING id",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();

        sqlx::query(
            "DELETE FROM off_topic_detections
         WHERE conversation_id = $1
           AND turn_number = 2",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();

        let next = reserve(&pool, id, 3).await;

        repo.commit_probability(&next, 0.1).await.unwrap();

        let excluded = excluded_message_ids(&pool, id).await.unwrap();

        assert!(!excluded.contains(&normal.context.message_id));
        assert!(excluded.contains(&blocked.context.message_id));
        assert!(excluded.contains(&warning));
        assert!(!excluded.contains(&next.context.message_id));
        assert_eq!(excluded.len(), 2);

        assert_eq!(effective_turn_count(&pool, id).await.unwrap(), 2);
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
        assert!(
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
            .unwrap()
        );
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
        assert!(
            !evaluate_with(&pool, &second.context, |_, _, _, _| async {
                panic!("expired job must not call provider")
            })
            .await
            .unwrap()
        );
    }
}
