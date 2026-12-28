//! 離題檢查：學生訊息送進教學 LLM 前先判斷是否離題；判定離題就回固定提示，不呼叫教學 LLM。
//!
//! 預設關閉（`Config::off_topic` 為 `None`）。檢查失敗、逾時或 AI 不可用時一律放行。
//! 被攔下的回合不算回合數，學生訊息與提示仍留在紀錄（總結與教師看得到），只從教學 LLM 的歷史排除。

use std::time::Duration;

use serde::Deserialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    AppState,
    ai::{AiError, AiProvider, StructuredRequest},
    chat::{Conversation, Message},
    classrooms::ai_store::ModelRef,
    observability::diagnostics::{AiActivity, Failure},
};

pub(crate) mod decisions;

/// 固定提示訊息的 `rules_version`，用來認出哪些 AI 訊息是提示。
macro_rules! warning_version {
    () => {
        "off-topic-guard-v1"
    };
}
pub(crate) use warning_version;

const INSTRUCTIONS: &str = include_str!("off_topic/instructions.txt");
/// 改動 `instructions.txt` 時遞增；存在每筆判斷結果上。
const INSTRUCTIONS_VERSION: &str = "v4";
const DECISION: &str = "off_topic";

#[derive(Debug, Clone)]
pub struct Settings {
    /// 離題機率達到這個值（含）就攔下。
    pub threshold: f64,
    /// 每個判斷模型的時限；超過就改試下一個備援，全部失敗才放行。
    pub timeout: Duration,
    /// 主模型供應商是 Gemini 的教室用這個決策模型判斷；`None` 表示不用。
    pub gemini_decisions_model: Option<String>,
    /// 主模型供應商是 OpenAI 的教室用這個決策模型判斷；`None`（預設）表示不用。
    /// 沒有決策模型可用時，用該對話原本的 AI 路由（教師選的供應商與模型，或系統 AI 設定）。
    pub openai_decisions_model: Option<String>,
}

impl Settings {
    pub const DEFAULT_THRESHOLD: f64 = 0.5;
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(3000);
    pub const DEFAULT_GEMINI_DECISIONS_MODEL: &str = "gemini-decision-2";
    const MAX_TIMEOUT: Duration = Duration::from_secs(10);

    /// 這家供應商要用的決策模型；沒有設定或沒有這種 API 時回 `None`。
    pub(crate) fn decisions_model(&self, provider: &str) -> Option<&str> {
        match provider {
            "gemini" => self.gemini_decisions_model.as_deref(),
            "openai" => self.openai_decisions_model.as_deref(),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(self.threshold > 0.0 && self.threshold <= 1.0) {
            return Err("OFF_TOPIC_THRESHOLD must be greater than 0 and at most 1".into());
        }
        if self.timeout < Duration::from_millis(100) || self.timeout > Self::MAX_TIMEOUT {
            return Err("OFF_TOPIC_TIMEOUT_MS must be between 100 and 10000".into());
        }
        Ok(())
    }
}

/// 怎麼呼叫判斷用的模型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// 決策 API：直接回傳機率，不產生文字
    Decisions,
    /// 一般模型：以結構化 JSON 輸出回傳機率
    Json,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Decisions => "decisions",
            Self::Json => "json",
        }
    }
}

/// 一個判斷模型：供應商、模型與呼叫方式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelChoice {
    pub provider: String,
    pub model: String,
    pub method: Method,
}

/// 管理者選的判斷模型，依嘗試順序（第一個是主模型）；空的表示沒有設定，照 `Settings` 的預設。
pub(crate) async fn model_choices(pool: &PgPool) -> Result<Vec<ModelChoice>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT provider, model, method FROM (
             SELECT 0 AS position, provider, model, method FROM off_topic_model
             UNION ALL
             SELECT position, provider, model, method FROM off_topic_fallbacks
         ) c ORDER BY position",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(provider, model, method)| ModelChoice {
            provider,
            model,
            method: if method == Method::Decisions.as_str() {
                Method::Decisions
            } else {
                Method::Json
            },
        })
        .collect())
}

/// 整組取代主模型與備援；`conn` 要在交易裡。
pub(crate) async fn set_model_choices(
    conn: &mut PgConnection,
    actor: Uuid,
    primary: &ModelChoice,
    fallbacks: &[ModelChoice],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO off_topic_model (provider, model, method, updated_by)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (singleton) DO UPDATE
            SET provider = $1, model = $2, method = $3, updated_by = $4, updated_at = now()",
    )
    .bind(&primary.provider)
    .bind(&primary.model)
    .bind(primary.method.as_str())
    .bind(actor)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM off_topic_fallbacks")
        .execute(&mut *conn)
        .await?;
    for (position, f) in (1_i16..).zip(fallbacks) {
        sqlx::query(
            "INSERT INTO off_topic_fallbacks (position, provider, model, method)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(position)
        .bind(&f.provider)
        .bind(&f.model)
        .bind(f.method.as_str())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// 清除主模型與備援；原本有設定才回傳主模型的供應商。`conn` 要在交易裡。
pub(crate) async fn clear_model_choices(
    conn: &mut PgConnection,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query("DELETE FROM off_topic_fallbacks")
        .execute(&mut *conn)
        .await?;
    sqlx::query_scalar("DELETE FROM off_topic_model RETURNING provider")
        .fetch_optional(conn)
        .await
}

/// 一間教室最多試幾個判斷模型（與管理者的主模型加備援相同），限制學生最長的等待。
const MAX_CLASSROOM_CHOICES: usize = 1 + crate::system_ai::key_store::MAX_FALLBACKS;

/// 教室可以試的判斷模型：只用教師為教室選的供應商（`primary` 與 `fallbacks`）。
///
/// 先試主模型供應商，再試教師設為備援的供應商；同一組內照管理者的順序。管理者沒有列到的供應商
/// 用 `Settings` 的預設決策模型，再沒有就用教師為它設的模型。
pub(crate) fn classroom_choices(
    chosen: Vec<ModelChoice>,
    primary: ModelRef,
    fallbacks: Vec<ModelRef>,
    settings: &Settings,
) -> Vec<ModelChoice> {
    let default = |m: ModelRef| {
        let (model, method) = match settings.decisions_model(&m.provider) {
            Some(default) => (default.to_owned(), Method::Decisions),
            None => (m.model, Method::Json),
        };
        ModelChoice {
            provider: m.provider,
            model,
            method,
        }
    };
    let (mut choices, mut others): (Vec<_>, Vec<_>) = chosen
        .into_iter()
        .partition(|c| c.provider == primary.provider);
    if choices.is_empty() {
        choices.push(default(primary));
    }
    others.retain(|c| fallbacks.iter().any(|f| f.provider == c.provider));
    choices.extend(others);
    for fallback in fallbacks {
        if !choices.iter().any(|c| c.provider == fallback.provider) {
            choices.push(default(fallback));
        }
    }
    choices.truncate(MAX_CLASSROOM_CHOICES);
    choices
}

/// 一次檢查的結果；`probability` 為 `None` 表示檢查沒有成功（放行）。
pub(crate) struct Detection {
    probability: Option<f64>,
    threshold: f64,
    model: Option<String>,
}

impl Detection {
    pub(crate) fn blocks(&self) -> bool {
        self.probability.is_some_and(|p| p >= self.threshold)
    }

    fn status(&self) -> &'static str {
        match self.probability {
            None => "unavailable",
            Some(_) if self.blocks() => "off_topic",
            Some(_) => "on_topic",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Input {
    pub topic: String,
    pub question: String,
    pub answer: String,
}

impl Input {
    /// 驗證模型用的固定內容，不含任何學生資料。
    pub(crate) fn probe() -> Self {
        Self {
            topic: "Is lying always wrong?".into(),
            question: "Can a lie be kind?".into(),
            answer: "Yes, sometimes.".into(),
        }
    }

    /// `history` 是教學 LLM 的歷史（已排除被攔下的回合）；`new` 是還沒存進資料庫的學生訊息。
    /// 上一則 AI 訊息之後的學生訊息都算這次的回答。
    fn new(conversation: &Conversation, history: &[Message], new: Option<&str>) -> Self {
        let answered = history
            .iter()
            .rposition(|m| m.role != "student")
            .map_or(0, |i| i + 1);
        let topic = std::iter::once(conversation.title.as_str())
            .chain(conversation.guiding_questions.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        let question = match answered.checked_sub(1) {
            Some(i) => history[i].content.clone(),
            None => topic.clone(),
        };
        let answer = history[answered..]
            .iter()
            .map(|m| m.content.as_str())
            .chain(new)
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            topic,
            question,
            answer,
        }
    }
}

/// 回覆前的檢查：回傳是否要攔下最後一則學生訊息。同一則訊息已有結果時沿用（重試不重新判斷）。
pub(crate) async fn blocks_reply(
    state: &AppState,
    user: Uuid,
    conversation: &Conversation,
    history: &[Message],
) -> bool {
    let Some(settings) = &state.config.off_topic else {
        return false;
    };
    let Some(student) = history.last().filter(|m| m.role == "student") else {
        return false;
    };
    let known: Result<Option<String>, sqlx::Error> = sqlx::query_scalar(
        "SELECT status FROM off_topic_detections
         WHERE message_id = $1 AND status <> 'unavailable'",
    )
    .bind(student.id)
    .fetch_optional(&state.pool)
    .await;
    match known {
        Ok(Some(status)) => return status == "off_topic",
        Ok(None) => {}
        Err(e) => {
            tracing::warn!(class = %crate::error::db_error_class(&e), "off-topic lookup failed");
            return false;
        }
    }
    let input = Input::new(conversation, history, None);
    let detection = detect(state, settings, user, conversation, input).await;
    let recorded = async {
        let mut conn = state.pool.acquire().await?;
        record(&mut conn, conversation.id, student.id, &detection).await
    };
    if let Err(e) = recorded.await {
        tracing::warn!(class = %crate::error::db_error_class(&e), "failed to record off-topic check");
    }
    detection.blocks()
}

/// 這則訊息會讓對話達到回合上限而直接結束時，在保存前先檢查：離題的回答不該用掉最後一回合。
/// 這時還沒寫入任何東西、也沒取得回覆權利，所以請求中斷不會留下卡住的對話。
/// 功能關閉或還沒到上限時不呼叫 AI，回傳 `None`。一併回傳計入的額度：訊息確實存下後呼叫端才退回，
/// 送出被拒（例如同時送出多則）時照計。
pub(crate) async fn check_at_turn_limit(
    state: &AppState,
    user: Uuid,
    id: Uuid,
    content: &str,
) -> Result<Option<(Detection, std::time::Instant)>, crate::error::ApiError> {
    let Some(settings) = &state.config.off_topic else {
        return Ok(None);
    };
    // 已有回覆進行中時這次送出會被拒絕，不必先花一次 AI 呼叫
    let at_limit: bool = sqlx::query_scalar(concat!(
        "SELECT EXISTS (
             SELECT 1 FROM conversations c
             WHERE c.id = $1 AND c.user_id = $3 AND c.status = 'active'
               AND c.turn_count + 1 >= $4 AND NOT c.dimension_rules
               AND NOT EXISTS (SELECT 1 FROM exploration_states x
                               WHERE x.conversation_id = c.id AND x.mode = 'local_active')
               AND ",
        generation_unclaimed!(),
        ")",
    ))
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .bind(user)
    .bind(state.config.max_turns as i32)
    .fetch_one(&state.pool)
    .await?;
    if !at_limit {
        return Ok(None);
    }
    let conversation = {
        let mut conn = state.pool.acquire().await?;
        crate::classrooms::writable_conversation(&mut conn, user, id).await?
    };
    // 額度用完的人不能靠這條路徑一直觸發 AI 呼叫；沒有額度就不檢查，照原規則結束對話
    let Ok(slot) = state.charge_ai(user) else {
        return Ok(None);
    };
    let history = crate::chat::load_ai_history(state, id).await?;
    let input = Input::new(&conversation, &history, Some(content));
    let detection = detect(state, settings, user, &conversation, input).await;
    Ok(Some((detection, slot)))
}

pub(crate) async fn record(
    conn: &mut PgConnection,
    conversation: Uuid,
    message: Uuid,
    detection: &Detection,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO off_topic_detections
             (message_id, conversation_id, status, probability, threshold, model, instructions_version)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (message_id) DO UPDATE
         SET status = EXCLUDED.status, probability = EXCLUDED.probability,
             threshold = EXCLUDED.threshold, model = EXCLUDED.model,
             instructions_version = EXCLUDED.instructions_version, created_at = now()",
    )
    .bind(message)
    .bind(conversation)
    .bind(detection.status())
    .bind(detection.probability)
    .bind(detection.threshold)
    .bind(&detection.model)
    .bind(INSTRUCTIONS_VERSION)
    .execute(conn)
    .await?;
    Ok(())
}

async fn detect(
    state: &AppState,
    settings: &Settings,
    user: Uuid,
    conversation: &Conversation,
    input: Input,
) -> Detection {
    let activity = AiActivity::new("off_topic_check", Some(user), conversation.classroom_id);
    let result = activity
        .run(state, None, 0, async {
            probability(state, settings, conversation, input).await
        })
        .await;
    let (probability, model) = match result {
        Ok((probability, model)) => (Some(probability), Some(model)),
        Err(_) => (None, None),
    };
    Detection {
        probability,
        threshold: settings.threshold,
        model,
    }
}

pub(crate) async fn within<T>(
    limit: Duration,
    work: impl Future<Output = Result<T, AiError>>,
) -> Result<T, AiError> {
    tokio::time::timeout(limit, work)
        .await
        .unwrap_or_else(|_| Err(AiError::classified(Failure::Timeout)))
}

async fn probability(
    state: &AppState,
    settings: &Settings,
    conversation: &Conversation,
    input: Input,
) -> Result<(f64, String), AiError> {
    let classroom = conversation.classroom_id;
    let route = within(settings.timeout, async {
        Ok(state.off_topic_route(classroom, settings).await)
    })
    .await?;
    if let Some(route) = route {
        return route.probability(&input, settings.timeout).await;
    }
    // 教室的學生訊息只用教師自己的 key 檢查；沒有可用的就放行，不改用系統 key
    if classroom.is_some() && state.config.classroom_ai_routing {
        return Err(AiError::classified(Failure::ClassroomUnavailable));
    }
    within(settings.timeout, async {
        let route = state
            .ai_for_conversation(classroom, Some(conversation.id))
            .await?;
        ask_json(route.ai.as_ref(), &input).await
    })
    .await
}

/// 請一般模型以 JSON 回傳機率；一併回傳實際回答的模型。
pub(crate) async fn ask_json(ai: &dyn AiProvider, input: &Input) -> Result<(f64, String), AiError> {
    let completion = ai.complete_json(request(input)).await?;
    let probability = parse(&completion.content)
        .ok_or_else(|| AiError::invalid_output().with_model(&completion.model))?;
    Ok((probability, completion.model))
}

fn request(input: &Input) -> StructuredRequest {
    StructuredRequest {
        system: format!(
            "{INSTRUCTIONS}\n【輸出】\n\n只輸出 JSON：off_topic_probability 是 answer 離題的機率，0 表示確定未離題，1 表示確定離題。"
        ),
        input: json!({
            "topic": input.topic,
            "question": input.question,
            "answer": input.answer,
        }),
        schema: json!({
            "type": "object",
            "properties": {"off_topic_probability": {"type": "number"}},
            "required": ["off_topic_probability"],
            "additionalProperties": false,
        }),
        name: DECISION.into(),
    }
}

fn parse(content: &str) -> Option<f64> {
    #[derive(Deserialize)]
    struct Output {
        off_topic_probability: f64,
    }
    let output: Output = serde_json::from_str(content).ok()?;
    valid(output.off_topic_probability)
}

fn valid(probability: f64) -> Option<f64> {
    (0.0..=1.0).contains(&probability).then_some(probability)
}

/// 模型在回覆前判斷離題時的固定回覆：一句話，再問回原本的問題（需求方 2026-12-28：不做、也不讓學生選）。
/// `again`：上一則 AI 訊息也是這種回覆，換一句話，才不會連續兩次一模一樣。
pub(crate) fn back_to(language: &str, question: Option<&str>, again: bool) -> String {
    let Some(question) = question else {
        return warning(language).to_owned();
    };
    let line = match language {
        "en" if again => "That is outside this discussion too. Let's finish this question first.",
        "es" if again => "Eso tampoco es de esta conversación. Terminemos primero esta pregunta.",
        "en" => {
            "I can't help with that here, but I'd still like to hear what you think about this one."
        }
        "es" => {
            "Aquí no puedo ayudarte con eso, pero me gustaría saber qué piensas de esta pregunta."
        }
        _ if again => "這個也不在今天的題目裡，我們先把剛才那題想完。",
        _ => "這個我在這裡幫不上忙，不過剛才那題我還想聽聽你的想法。",
    };
    format!("{line}\n\n{question}")
}

pub(crate) fn warning(language: &str) -> &'static str {
    match language {
        "en" => {
            "Your response appears to be off-topic. Please return to the original question and try again."
        }
        "es" => {
            "Tu respuesta parece desviarse del tema. Por favor, vuelve a la pregunta original e inténtalo de nuevo."
        }
        _ => "你的回答似乎偏離了目前的討論主題，請回到原本的問題並重新回答。",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_probability_between_zero_and_one_is_accepted() {
        assert_eq!(parse(r#"{"off_topic_probability":0.5}"#), Some(0.5));
        assert_eq!(parse(r#"{"off_topic_probability":1}"#), Some(1.0));
        for bad in [
            r#"{"off_topic_probability":1.01}"#,
            r#"{"off_topic_probability":-0.1}"#,
            r#"{"off_topic_probability":null}"#,
            "{}",
            "not json",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_threshold_is_inclusive_and_a_failed_check_never_blocks() {
        let detection = |probability| Detection {
            probability,
            threshold: 0.5,
            model: None,
        };
        assert_eq!(detection(Some(0.5)).status(), "off_topic");
        assert_eq!(detection(Some(0.49)).status(), "on_topic");
        assert_eq!(detection(None).status(), "unavailable");
        assert!(!detection(None).blocks());
    }

    #[test]
    fn classrooms_only_get_models_of_providers_their_teacher_chose() {
        use Method::{Decisions, Json};
        let model = |provider: &str, model: &str, method| ModelChoice {
            provider: provider.into(),
            model: model.into(),
            method,
        };
        let teacher = |provider: &str| ModelRef {
            provider: provider.into(),
            model: format!("teacher-{provider}"),
        };
        let settings = Settings {
            threshold: 0.5,
            timeout: Settings::DEFAULT_TIMEOUT,
            gemini_decisions_model: Some("default".into()),
            openai_decisions_model: None,
        };
        let choices = |chosen: &[ModelChoice], primary: &str, fallbacks: &[&str]| {
            let fallbacks = fallbacks.iter().map(|p| teacher(p)).collect();
            classroom_choices(chosen.to_vec(), teacher(primary), fallbacks, &settings)
        };
        let openai = model("openai", "o", Json);
        let g1 = model("gemini", "g1", Decisions);
        let g2 = model("gemini", "g2", Json);
        let chosen = [openai.clone(), g1.clone(), g2.clone()];
        // 沒選的供應商不用；教師的主模型供應商先試，備援供應商在後
        assert_eq!(choices(&chosen, "gemini", &[]), [g1.clone(), g2.clone()]);
        assert_eq!(
            choices(&chosen, "gemini", &["openai"]),
            [g1.clone(), g2.clone(), openai.clone()]
        );
        // 管理者沒有列到的供應商用預設或教師設的模型
        assert_eq!(
            choices(
                std::slice::from_ref(&openai),
                "deepseek",
                &["gemini", "openai"]
            ),
            [
                model("deepseek", "teacher-deepseek", Json),
                openai.clone(),
                model("gemini", "default", Decisions),
            ]
        );
        // 最多四個
        let many = [g1.clone(), g2.clone(), g1, g2];
        assert_eq!(choices(&many, "gemini", &["openai"]), many);
    }

    #[test]
    fn settings_outside_the_allowed_range_are_rejected() {
        let settings = |threshold, ms| Settings {
            threshold,
            timeout: Duration::from_millis(ms),
            gemini_decisions_model: None,
            openai_decisions_model: None,
        };
        assert!(settings(0.5, 3000).validate().is_ok());
        assert!(settings(1.0, 10_000).validate().is_ok());
        for (threshold, ms) in [
            (0.0, 3000),
            (1.1, 3000),
            (f64::NAN, 3000),
            (0.5, 0),
            (0.5, 10_001),
        ] {
            assert!(settings(threshold, ms).validate().is_err());
        }
    }
}
