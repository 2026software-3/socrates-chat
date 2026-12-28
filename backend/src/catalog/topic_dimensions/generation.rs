use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use sqlx::types::Json as SqlJson;
use uuid::Uuid;

use super::{
    Dimension, IDS, LANGUAGES, Localized, TopicDimensions, load,
    prompts::{
        PROMPT_VERSION, STANCE_GENERATION_RULES, STANCE_VERSION, build_request,
        build_translation_request, clean_translation, parse_generation, parse_translation,
        translation_text,
    },
};
use crate::{
    AppState,
    ai::job_store,
    ai::{StructuredRequest, collect_json},
    error::ApiError,
    mutex::lock,
};

const ATTEMPTS_WHILE_TOPIC_EDITED_MEANWHILE: usize = 2;
/// schema 只保證形狀；內容不合格（空白、過長、名稱重複）或供應商出錯時再要一次。
const GENERATION_ATTEMPTS: usize = 2;

#[derive(Default)]
pub struct Jobs(Mutex<HashSet<Uuid>>);

struct JobGuard(Arc<Jobs>, Uuid);

impl Jobs {
    fn start(self: &Arc<Self>, id: Uuid) -> Option<JobGuard> {
        lock(&self.0)
            .insert(id)
            .then(|| JobGuard(Arc::clone(self), id))
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        lock(&self.0.0).remove(&self.1);
    }
}

pub(super) async fn run_generation(state: AppState, job: Uuid, id: Uuid, language: String) {
    crate::observability::telemetry::in_component_span(
        "background_job",
        "topic_dimensions",
        async {
            let job_metric = state.metrics.track_background_job("topic_dimensions");
            if !job_store::try_start(&state.pool, job).await {
                job_metric.finish("failed");
                return;
            }
            let outcome = match generate_inner(&state, id, &language).await {
                Ok(false) => Err("ai_unavailable"),
                Err(error) => {
                    tracing::warn!(
                        topic_id = %id,
                        code = error.code,
                        status = error.status.as_u16(),
                        "topic dimensions job failed"
                    );
                    Err("internal")
                }
                Ok(true) => {
                    let done: Result<bool, sqlx::Error> = sqlx::query_scalar(
                        "SELECT dimensions IS NOT NULL FROM topics WHERE id = $1",
                    )
                    .bind(id)
                    .fetch_optional(&state.pool)
                    .await
                    .map(|v| v.unwrap_or(false));
                    match done {
                        Ok(true) => Ok(()),
                        Ok(false) => Err("ai_unavailable"),
                        Err(_) => Err("internal"),
                    }
                }
            };
            let status = if outcome.is_ok() { "ok" } else { "failed" };
            let finished = match outcome {
                Ok(()) => job_store::finish_ready(&state.pool, job, &serde_json::json!({})).await,
                Err(code) => job_store::finish_failed(&state.pool, job, code).await,
            };
            if let Err(error) = finished {
                tracing::error!(
                    class = %crate::error::db_error_class(&error),
                    "topic dimensions job bookkeeping failed"
                );
            }
            job_metric.finish(status);
        },
    )
    .await;
}

/// Starts generation in the background so creating or editing a topic does not
/// wait for the AI. Failures are logged and left for the teacher to retry.
pub fn spawn(state: &AppState, id: Uuid, source: &str) {
    let state = state.clone();
    let source = source.to_owned();
    tokio::spawn(crate::observability::diagnostics::inherit_request(
        crate::observability::telemetry::in_component_span(
            "background_job",
            "topic_dimensions",
            async move {
                let job_metric = state.metrics.track_background_job("topic_dimensions");
                match generate_inner(&state, id, &source).await {
                    Ok(true) => job_metric.finish("ok"),
                    Ok(false) => job_metric.finish("failed"),
                    Err(error) => {
                        tracing::warn!(
                            topic_id = %id,
                            code = error.code,
                            status = error.status.as_u16(),
                            "failed to generate topic dimensions"
                        );
                        job_metric.finish("failed");
                    }
                }
            },
        ),
    ));
}

pub(super) fn source_language(language: &str) -> &'static str {
    LANGUAGES
        .iter()
        .copied()
        .find(|supported| *supported == language)
        .unwrap_or(LANGUAGES[0])
}

/// A completed set is immutable to generation, even if another request already filled it.
/// Only one generation per topic runs at a time; a concurrent call returns immediately.
pub async fn generate(state: &AppState, id: Uuid, source: &str) -> Result<(), ApiError> {
    let _ = generate_inner(state, id, source).await?;
    Ok(())
}

async fn generate_inner(state: &AppState, id: Uuid, source: &str) -> Result<bool, ApiError> {
    let source = source_language(source);
    let Some(_job) = state.dimension_jobs.start(id) else {
        return Ok(true);
    };
    for _ in 0..ATTEMPTS_WHILE_TOPIC_EDITED_MEANWHILE {
        let topic = {
            let mut conn = state.pool.acquire().await?;
            load(&mut conn, id).await?
        };
        if topic.dimensions.is_some() {
            return backfill_translations(state, id, &topic).await;
        }
        let Some((dimensions, pending)) = prepare(state, &topic, source).await else {
            return Ok(false);
        };
        let stored = sqlx::query(
            "UPDATE topics SET dimensions = $2, dimensions_prompt_version = $3,
                        dimensions_language = $4, dimensions_pending_languages = $5
                     WHERE id = $1 AND dimensions IS NULL AND title = $6 AND guiding_questions = $7",
        )
        .bind(id)
        .bind(SqlJson(dimensions))
        .bind(if topic.radar_scale == "stance" {
            STANCE_VERSION
        } else {
            PROMPT_VERSION
        })
        .bind(source)
        .bind(pending)
        .bind(topic.title)
        .bind(topic.guiding_questions)
        .execute(&state.pool)
        .await?;
        if stored.rows_affected() > 0 {
            return Ok(true);
        }
    }
    Ok(true)
}

/// 產生時翻譯失敗的語言留在 `dimensions_pending_languages`，原本沒有任何路徑補翻（staging 上西文欄位一直是中文）。
/// 重試時只補這些語言的名稱與說明（評分準則只有原文）；教師在這期間手動改過的語言已不在清單上，不覆蓋。
/// 全部補齊才回 `true`。
async fn backfill_translations(
    state: &AppState,
    id: Uuid,
    topic: &TopicDimensions,
) -> Result<bool, ApiError> {
    let (Some(dimensions), Some(source)) = (&topic.dimensions, &topic.dimensions_language) else {
        return Ok(true);
    };
    let source = source_language(source);
    let targets: Vec<&str> = LANGUAGES
        .iter()
        .copied()
        .filter(|lang| {
            *lang != source && topic.dimensions_pending_languages.iter().any(|p| p == lang)
        })
        .collect();
    if topic.dimensions_pending_languages.is_empty() {
        return Ok(true);
    }
    let original = source_text(&dimensions.0, source);
    let text: [&str; 12] = original.each_ref().map(String::as_str);
    let limit = state
        .config
        .ai_total_timeout
        .min(std::time::Duration::from_secs(30));
    let translated = futures_util::future::join_all(targets.iter().map(|target| async move {
        let result = tokio::time::timeout(limit, translate(state, source, target, text))
            .await
            .ok()
            .flatten();
        (*target, result)
    }))
    .await;
    let mut tx = state.pool.begin().await?;
    let mut current: TopicDimensions = sqlx::query_as(
        "SELECT radar_scale, title, guiding_questions, dimensions, dimensions_prompt_version,
                dimensions_language, dimensions_pending_languages, has_had_conversation FROM topics
         WHERE id = $1 FOR NO KEY UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(ApiError::not_found)?;
    // 翻譯期間原文被改、維度被清掉或重產：這批譯文已不對應，丟掉
    if current.dimensions_language != topic.dimensions_language
        || current
            .dimensions
            .as_ref()
            .map(|d| source_text(&d.0, source))
            .as_ref()
            != Some(&original)
    {
        return Ok(false);
    }
    current
        .dimensions_pending_languages
        .retain(|lang| lang != source);
    if let Some(dimensions) = current.dimensions.as_mut() {
        for (target, text) in translated {
            let Some(text) = text else { continue };
            if !current
                .dimensions_pending_languages
                .iter()
                .any(|p| p == target)
            {
                continue;
            }
            let slot = LANGUAGES
                .iter()
                .position(|lang| *lang == target)
                .expect("targets come from LANGUAGES");
            let mut text = text.into_iter();
            for dimension in dimensions.iter_mut() {
                dimension
                    .name
                    .set(slot, text.next().expect("translation has 12 strings"));
                dimension
                    .description
                    .set(slot, text.next().expect("translation has 12 strings"));
            }
            current
                .dimensions_pending_languages
                .retain(|lang| lang != target);
        }
    }
    sqlx::query(
        "UPDATE topics SET dimensions = $2, dimensions_pending_languages = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(&current.dimensions)
    .bind(&current.dimensions_pending_languages)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(current.dimensions_pending_languages.is_empty())
}

/// 要翻譯的 12 個字串：每個維度的名稱與說明，依 `translation_text` 的順序。
fn source_text(dimensions: &[Dimension; 6], language: &str) -> [String; 12] {
    std::array::from_fn(|index| {
        let dimension = &dimensions[index / 2];
        if index.is_multiple_of(2) {
            dimension.name.get(language).to_owned()
        } else {
            dimension.description.get(language).to_owned()
        }
    })
}

async fn prepare(
    state: &AppState,
    topic: &TopicDimensions,
    source: &str,
) -> Option<([Dimension; 6], Vec<String>)> {
    let mut request = build_request(&topic.title, &topic.guiding_questions, source);
    if topic.radar_scale == "stance" {
        request.system = format!("{STANCE_VERSION}: Write in {source}. {STANCE_GENERATION_RULES}");
    }
    let generation = async {
        for _ in 0..GENERATION_ATTEMPTS {
            if let Ok(raw) = ask(state, request.clone()).await
                && let Some(valid) = parse_generation(&raw)
            {
                return Some(valid);
            }
        }
        None
    };
    let drafts = tokio::time::timeout(state.config.ai_total_timeout, generation)
        .await
        .ok()??;
    let original = translation_text(&drafts);
    let localize = |target| async move {
        if source == target {
            Some(original.map(str::to_owned))
        } else {
            let limit = state
                .config
                .ai_total_timeout
                .min(std::time::Duration::from_secs(30));
            tokio::time::timeout(limit, translate(state, source, target, original))
                .await
                .ok()
                .flatten()
        }
    };
    let (zh, en, es) = tokio::join!(localize("zh-TW"), localize("en"), localize("es"));
    let mut pending = Vec::new();
    let mut translation = |text: Option<[String; 12]>, language: &str| {
        text.unwrap_or_else(|| {
            pending.push(language.to_owned());
            original.map(str::to_owned)
        })
        .into_iter()
    };
    let mut zh = translation(zh, "zh-TW");
    let mut en = translation(en, "en");
    let mut es = translation(es, "es");
    let mut drafts = drafts.into_iter();
    let dimensions = IDS.map(|id| Dimension {
        id: id.to_owned(),
        name: Localized {
            zh_tw: zh.next().expect("translation has 12 strings"),
            en: en.next().expect("translation has 12 strings"),
            es: es.next().expect("translation has 12 strings"),
        },
        description: Localized {
            zh_tw: zh.next().expect("translation has 12 strings"),
            en: en.next().expect("translation has 12 strings"),
            es: es.next().expect("translation has 12 strings"),
        },
        rubric: drafts.next().expect("one draft per dimension").rubric,
    });
    Some((dimensions, pending))
}

async fn ask(state: &AppState, request: StructuredRequest) -> Result<String, crate::ai::AiError> {
    crate::observability::telemetry::in_component_span("ai", "topic_dimensions", async {
        let system = state.system_route().await;
        collect_json(system.ai.as_ref(), request, state.config.ai_total_timeout).await
    })
    .await
}

async fn translate(
    state: &AppState,
    source: &str,
    target: &str,
    text: [&str; 12],
) -> Option<[String; 12]> {
    if let Some(provider) = &state.google_translation
        && let Some(translated) = provider
            .translate(source, target, text)
            .await
            .and_then(clean_translation)
    {
        return Some(translated);
    }
    let started = std::time::Instant::now();
    let request = build_translation_request(source, target, text);
    let result = ask(state, request)
        .await
        .ok()
        .and_then(|raw| parse_translation(&raw));
    state.metrics.record_translation(
        "ai",
        if result.is_some() { "ok" } else { "error" },
        started.elapsed(),
    );
    result
}
