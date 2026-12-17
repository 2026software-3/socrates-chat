use std::time::Duration;

use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    AppState,
    ai::{
        AiError, AiRequest, ChatRole, ChatTurn, TranslatableSummary,
        build_summary_translation_prompt, collect_background, parse_summary_translation,
        validated_summary_translation,
    },
    google_translation::TIMEOUT as GOOGLE_TIMEOUT,
    summary::MASKED,
};

const BATCH_SIZE: usize = 16;

pub fn spawn_worker(state: AppState, retry_delay: Duration) {
    tokio::spawn(async move {
        loop {
            match process_batch(&state, retry_delay).await {
                Ok(BATCH_SIZE) => continue,
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(class = %crate::error::db_error_class(&error), "summary translation job failed")
                }
            }
            tokio::select! {
                () = tokio::time::sleep(retry_delay) => {},
                () = state.summary_translation_wake.notified() => {},
            }
        }
    });
}

/// Discover new and pre-existing summaries without touching their original data.
pub async fn process_batch(state: &AppState, retry_delay: Duration) -> Result<usize, sqlx::Error> {
    sqlx::query(
        "INSERT INTO summary_translations (conversation_id, language)
         SELECT s.conversation_id, target.language
         FROM summaries s
         JOIN conversations c ON c.id = s.conversation_id
         CROSS JOIN (VALUES ('zh-TW'), ('en'), ('es')) AS target(language)
         WHERE s.status = 'ready' AND target.language <> c.language
           AND NOT EXISTS (
               SELECT 1 FROM summary_translations t
               WHERE t.conversation_id = s.conversation_id AND t.language = target.language
           )
         ON CONFLICT (conversation_id, language) DO NOTHING",
    )
    .execute(&state.pool)
    .await?;

    for count in 0..BATCH_SIZE {
        if !process_next(state, retry_delay).await? {
            return Ok(count);
        }
    }
    Ok(BATCH_SIZE)
}

#[derive(FromRow)]
struct Job {
    conversation_id: Uuid,
    source_language: String,
    language: String,
    stance: String,
    reasons: String,
    starting_point: Option<String>,
    take_away_question: Option<String>,
}

/// 送去翻譯前遮蔽各欄位的個資（S-02.6）。
pub(crate) fn masked(fields: TranslatableSummary) -> TranslatableSummary {
    use crate::pii::mask;
    TranslatableSummary {
        stance: mask(fields.stance),
        reasons: mask(fields.reasons),
        starting_point: fields.starting_point.map(mask),
        take_away_question: fields.take_away_question.map(mask),
    }
}

async fn process_next(state: &AppState, retry_delay: Duration) -> Result<bool, sqlx::Error> {
    let token = Uuid::new_v4();
    let lease = GOOGLE_TIMEOUT + state.config.ai_total_timeout + Duration::from_secs(5);
    let job: Option<Job> = sqlx::query_as(
        "WITH next_job AS (
             SELECT t.conversation_id, c.language AS source_language, t.language, s.stance, s.reasons,
                    s.starting_point, s.take_away_question
             FROM summary_translations t
             JOIN summaries s ON s.conversation_id = t.conversation_id
             JOIN conversations c ON c.id = t.conversation_id
             WHERE t.stance IS NULL AND t.available_at <= now() AND s.status = 'ready'
             ORDER BY t.available_at, t.conversation_id, t.language
             LIMIT 1 FOR UPDATE OF t SKIP LOCKED
         )
         UPDATE summary_translations t
         SET attempt_token = $1, available_at = clock_timestamp() + make_interval(secs => $2)
         FROM next_job j
         WHERE t.conversation_id = j.conversation_id AND t.language = j.language
         RETURNING j.conversation_id, j.source_language, j.language, j.stance, j.reasons,
                   j.starting_point, j.take_away_question",
    )
    .bind(token)
    .bind(lease.as_secs_f64())
    .fetch_optional(&state.pool)
    .await?;
    let Some(job) = job else {
        return Ok(false);
    };
    crate::telemetry::in_component_span("background_job", "summary_translation_worker", async {
        let job_metric = state
            .metrics
            .track_background_job("summary_translation_worker");
        let fields = masked(TranslatableSummary {
            stance: job.stance,
            reasons: job.reasons,
            starting_point: job.starting_point,
            take_away_question: job.take_away_question,
        });
        let result = match via_google(state, &job.source_language, &job.language, &fields).await {
            Some(translation) => Some(translation),
            None => via_ai(state, &job.language, &fields).await.ok(),
        };
        let succeeded = result.is_some();
        let (stance, reasons, starting_point, take_away_question) =
            result.map_or((None, None, None, None), |result| {
                (
                    Some(result.stance),
                    Some(result.reasons),
                    result.starting_point,
                    result.take_away_question,
                )
            });
        let updated = sqlx::query(
            "UPDATE summary_translations SET stance = $3, reasons = $4, starting_point = $7,
                    take_away_question = $8, attempt_token = NULL,
                    available_at = clock_timestamp() + make_interval(secs => $5)
             WHERE conversation_id = $1 AND language = $2 AND attempt_token = $6 AND stance IS NULL",
        )
        .bind(job.conversation_id)
        .bind(job.language)
        .bind(stance)
        .bind(reasons)
        .bind(retry_delay.as_secs_f64())
        .bind(token)
        .bind(starting_point)
        .bind(take_away_question)
        .execute(&state.pool)
        .await;
        match updated {
            Ok(_) => {
                job_metric.finish(if succeeded { "ok" } else { "failed" });
                Ok(true)
            }
            Err(e) => {
                job_metric.finish("failed");
                Err(e)
            }
        }
    })
    .await
}

pub(crate) async fn via_google(
    state: &AppState,
    source: &str,
    target: &str,
    fields: &TranslatableSummary,
) -> Option<TranslatableSummary> {
    let google = state.google_translation.as_ref()?;
    let translated: Vec<String> = match fields.texts()[..] {
        [a, b] => google.translate(source, target, [a, b]).await?.into(),
        [a, b, c] => google.translate(source, target, [a, b, c]).await?.into(),
        [a, b, c, d] => google.translate(source, target, [a, b, c, d]).await?.into(),
        _ => return None,
    };
    let result = validated_summary_translation(fields, translated)?;
    preserves_tokens(fields, &result).then_some(result)
}

pub(crate) async fn via_ai(
    state: &AppState,
    target: &str,
    fields: &TranslatableSummary,
) -> Result<TranslatableSummary, AiError> {
    let req = AiRequest {
        system: format!(
            "{} Keep [EMAIL], [PHONE], [NATIONAL_ID], [STUDENT_ID] and the fixed masking field 'message' exactly as provided.",
            build_summary_translation_prompt(target),
        ),
        messages: vec![ChatTurn {
            role: ChatRole::User,
            content: serde_json::json!(fields).to_string(),
        }],
    };
    let started = std::time::Instant::now();
    let system = state.system_route().await;
    let outcome = crate::telemetry::in_component_span("ai", "summary_translation", async {
        let raw =
            collect_background(system.ai.as_ref(), req, state.config.ai_total_timeout).await?;
        let result = parse_summary_translation(&raw, fields).ok_or_else(AiError::invalid_output)?;
        preserves_tokens(fields, &result)
            .then_some(result)
            .ok_or_else(AiError::invalid_output)
    })
    .await;
    state.metrics.record_translation(
        "ai",
        if outcome.is_ok() { "ok" } else { "error" },
        started.elapsed(),
    );
    outcome
}

fn preserves_tokens(fields: &TranslatableSummary, result: &TranslatableSummary) -> bool {
    const TOKENS: [&str; 4] = ["[EMAIL]", "[PHONE]", "[NATIONAL_ID]", "[STUDENT_ID]"];
    fields
        .texts()
        .into_iter()
        .zip(result.texts())
        .all(|(source, translated)| {
            (source != MASKED || translated == MASKED)
                && TOKENS
                    .iter()
                    .all(|token| source.matches(token).count() == translated.matches(token).count())
        })
}
