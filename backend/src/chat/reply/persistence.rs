use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    ai::{TurnMeta, rules_version},
    chat::{Conversation, Message, heard_only},
    exploration_store::repair::{
        control::{self, Decision},
        guidance,
    },
};

/// 嘗試取得這場對話的「正在產生回覆」權利；已有進行中的回覆時回傳 `false`。
pub async fn claim_generation(state: &AppState, id: Uuid) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(concat!(
        "UPDATE conversations SET generating_since = now()
         WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
    ))
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .execute(&state.pool)
    .await?;
    Ok(r.rows_affected() > 0)
}

pub(crate) async fn release_generation(state: &AppState, id: Uuid) {
    if let Err(e) = sqlx::query("UPDATE conversations SET generating_since = NULL WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await
    {
        tracing::error!(class = %crate::error::db_error_class(&e), "failed to release generation claim");
    }
}

pub(crate) async fn save_heard(state: &AppState, id: Uuid, chars: usize) {
    if let Err(e) = sqlx::query(
        "UPDATE messages SET heard_chars = $2
         WHERE role = 'ai' AND id = (
             SELECT id FROM messages WHERE conversation_id = $1 ORDER BY seq DESC LIMIT 1
         )",
    )
    .bind(id)
    .bind(i32::try_from(chars).unwrap_or(i32::MAX))
    .execute(&state.pool)
    .await
    {
        tracing::error!(class = %crate::error::db_error_class(&e), "failed to save what was heard");
    }
}

/// 存固定提示並退回這一回合：回合數恢復成這次未回覆的第一則學生訊息送出之前。
/// 對話已結束，或判斷的訊息已不是最後一則時不寫入，回傳 `None`。
pub(super) async fn save_off_topic_reply(
    state: &AppState,
    id: Uuid,
    student: Option<Uuid>,
    text: &str,
    release: bool,
) -> Result<Option<Uuid>, sqlx::Error> {
    let mut tx = state.pool.begin().await?;
    let active: Option<bool> =
        sqlx::query_scalar("SELECT status = 'active' FROM conversations WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let last: Option<Uuid> = sqlx::query_scalar(concat!(
        "SELECT id FROM messages WHERE conversation_id = $1 AND ",
        heard_only!(),
        " ORDER BY seq DESC LIMIT 1",
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if active != Some(true) || last.is_none() || last != student {
        return Ok(None);
    }
    sqlx::query(
        "UPDATE conversations c
         SET turn_count = GREATEST(0, COALESCE((
                 SELECT min(m.rewind_turn_count) FROM messages m
                 WHERE m.conversation_id = c.id AND m.role = 'student'
                   AND m.seq > COALESCE((SELECT max(a.seq) FROM messages a
                                         WHERE a.conversation_id = c.id AND a.role = 'ai'), 0)
             ), c.turn_count) - 1),
             generating_since = CASE WHEN $2 THEN NULL ELSE generating_since END
         WHERE id = $1",
    )
    .bind(id)
    .bind(release)
    .execute(&mut *tx)
    .await?;
    let message = sqlx::query_scalar(
        "INSERT INTO messages (conversation_id, role, content, rules_version)
         VALUES ($1, 'ai', $2, $3) RETURNING id",
    )
    .bind(id)
    .bind(text)
    .bind(crate::off_topic::warning_version!())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(message))
}

pub(super) struct Saved {
    pub message_id: Uuid,
    /// 存下的題型；學生要求結束、AI 沒再提問的動態回合一律是 `wrap_up`（見 `farewell_to_stop`）
    pub question_type: Option<String>,
    pub suggest_end: bool,
    pub ended: bool,
    pub released: bool,
}

/// 何時請學生考慮按「結束討論」：
/// - 對話已達 AI 可以收尾的條件（收斂；維度對話還要六維都覆蓋），只是模型這回合還沒收尾；
/// - 或 AI 已經道別（標 `wrap_up`、不以問號結尾），對話卻因條件未達而沒有結束，例如學生要求提早結束。
///   學生隨時可主動結束（S-03.3），這時不給結束按鈕，畫面就卡在 AI 道別之後（staging 2026-12-08 敷衍 C）。
pub(crate) fn suggest_end(
    converge_ready: bool,
    coverage_ready: bool,
    last_ai: Option<(&str, Option<&str>)>,
) -> bool {
    let farewell = last_ai.is_some_and(|(text, question_type)| {
        question_type == Some("wrap_up") && !ends_with_question(text)
    });
    (converge_ready && coverage_ready) || farewell
}

/// 題目維度、已覆蓋維度、上一則 AI 回覆問過的維度，以及這場對話裡 AI 問過的所有維度。AI 回覆一律算問過，
/// 不看語音聽了多少。
/// 覆蓋看「問過的所有維度」：維度問過、學生當下談別的、幾回合後才回答，仍是一輪追問與回應（S-03.3）。
const DIMENSION_STATE_SQL: &str = concat!(
    "SELECT t.dimensions, c.covered_dimensions,
        COALESCE((SELECT question_dimensions FROM messages
                  WHERE conversation_id=c.id AND role='ai' AND rules_version IS DISTINCT FROM '",
    crate::off_topic::warning_version!(),
    "' ORDER BY seq DESC LIMIT 1), '{}'),
        COALESCE((SELECT array_agg(DISTINCT d) FROM messages m, unnest(m.question_dimensions) d
                  WHERE m.conversation_id=c.id AND m.role='ai'), '{}')
     FROM conversations c LEFT JOIN topics t ON t.id=c.topic_id WHERE c.id=$1",
);

type DimensionState = (
    Option<serde_json::Value>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
);

pub(super) async fn dimension_context(
    pool: &sqlx::PgPool,
    id: Uuid,
) -> Result<(serde_json::Value, Vec<String>, Vec<String>), sqlx::Error> {
    let (dimensions, covered, asked, _): DimensionState = sqlx::query_as(DIMENSION_STATE_SQL)
        .bind(id)
        .fetch_one(pool)
        .await?;
    Ok((
        dimensions.unwrap_or(serde_json::Value::Null),
        covered,
        asked,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GenerationClaim {
    ReleaseWithReply,
    ReleaseAfterHeardSaved,
}

async fn dimension_coverage(
    tx: &mut sqlx::PgConnection,
    conv: &Conversation,
    meta: &TurnMeta,
) -> Result<(Vec<String>, bool), sqlx::Error> {
    if !conv.dimension_rules {
        return Ok((Vec::new(), true));
    }
    // Same row lock as stage/closing, so a retry or concurrent request cannot overwrite progress.
    let (dimensions, previous, _, ever_asked): DimensionState = sqlx::query_as(DIMENSION_STATE_SQL)
        .bind(conv.id)
        .fetch_one(&mut *tx)
        .await?;
    let covered = meta.dimensions.covered(&previous, &ever_asked);
    let complete = coverage_complete(dimensions.as_ref(), &covered);
    Ok((covered, complete))
}

/// 題目沒有維度時免除覆蓋要求（S-03.3）。
fn coverage_complete(dimensions: Option<&serde_json::Value>, covered: &[String]) -> bool {
    dimensions.is_none()
        || crate::chat::dimension_dialogue::IDS
            .iter()
            .all(|id| covered.iter().any(|c| c == id))
}

/// 對話目前是否該顯示「可以結束了」：給重新載入的詳情用，判斷與 SSE `done` 的 `suggest_end` 相同。
pub(crate) async fn current_suggest_end(
    pool: &sqlx::PgPool,
    conv: &Conversation,
    last: Option<&Message>,
) -> Result<bool, sqlx::Error> {
    let last_ai = last
        .filter(|m| m.role == "ai")
        .map(|m| (m.content.as_str(), m.question_type.as_deref()));
    // 先檢查不需查詢資料庫的捷徑：AI 已道別直接為 true，尚未達到收斂條件則必為 false
    if suggest_end(false, false, last_ai) {
        return Ok(true);
    }
    if !conv.converge_ready {
        return Ok(false);
    }
    let coverage_ready = if conv.dimension_rules {
        // 詳情頁只需要題目維度與已覆蓋維度
        let (dimensions, covered): (Option<serde_json::Value>, Vec<String>) = sqlx::query_as(
            "SELECT t.dimensions, c.covered_dimensions
               FROM conversations c LEFT JOIN topics t ON t.id = c.topic_id
              WHERE c.id = $1",
        )
        .bind(conv.id)
        .fetch_one(pool)
        .await?;
        coverage_complete(dimensions.as_ref(), &covered)
    } else {
        true
    };
    Ok(suggest_end(conv.converge_ready, coverage_ready, last_ai))
}

/// 動態維度的這回合是否是對「學生要求結束」的道別：分析標學生 `engagement: end`，而 AI 回覆沒有以問號結尾。
/// 只決定是否給結束按鈕，不結束對話，所以分析即使之後被伺服器拒收也照用。
fn farewell_to_stop(exploration: Option<&serde_json::Value>, text: &str) -> bool {
    exploration
        .and_then(|e| e.get("engagement"))
        .and_then(serde_json::Value::as_str)
        == Some("end")
        && !ends_with_question(text)
}

/// 回覆是否以問號結尾（全形或半形；結尾可再跟引號、括號與空白）。
pub(crate) fn ends_with_question(text: &str) -> bool {
    text.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | '」' | '』' | ')' | '）' | '”' | '’')
    })
    .ends_with(['?', '？'])
}

#[expect(clippy::too_many_arguments, reason = "保存回覆需要這一回合的完整資料")]
pub(super) async fn save_reply(
    state: &AppState,
    conv: &Conversation,
    text: &str,
    meta: &TurnMeta,
    claim: GenerationClaim,
    structured: bool,
    exploration: Option<&crate::exploration_store::Context>,
    decision: Decision,
) -> Result<Option<Saved>, sqlx::Error> {
    let mut tx = state.pool.begin().await?;
    let (status, stage, ready): (String, i16, bool) = sqlx::query_as(
        "SELECT status, stage, converge_ready FROM conversations WHERE id = $1 FOR UPDATE",
    )
    .bind(conv.id)
    .fetch_one(&mut *tx)
    .await?;
    if status != "active" {
        return Ok(None);
    }
    let new_stage = if meta.advance && stage < 3 {
        stage + 1
    } else {
        stage
    };
    let local = exploration.is_some_and(|c| c.registry.local_autonomy);
    // 學生明確要求結束整個討論、AI 這回合沒有再提問：這則回覆就是道別，記成 wrap_up，畫面才會給結束按鈕
    // （2026-12-08 規則，2026-12-11 需求方決定動態維度也維持請學生按「結束討論」、不自動結束）。
    // staging 2026-12-09～10 學生要求結束的 21 個動態回合裡，9 個 AI 道別卻沒標 wrap_up，學生看不到按鈕。
    let question_type = if decision.reply(&conv.language).is_some()
        || (local && farewell_to_stop(meta.exploration.as_ref(), text))
    {
        Some("wrap_up".to_owned())
    } else if meta.subject.is_care() {
        None
    } else {
        meta.question_type.clone()
    };
    let field = |key: &str| {
        meta.exploration
            .as_ref()
            .and_then(|v| v.get(key))
            .and_then(serde_json::Value::as_str)
    };
    let audit = decision.audit(
        field("engagement"),
        field("wrapup_intent"),
        question_type.as_deref() == Some("wrap_up"),
        ends_with_question(text),
    );
    let audit = if meta.subject.is_care() {
        Some(control::SET_ASIDE)
    } else {
        audit
    };
    let managed_dialogue = decision != Decision::Continue;
    let control_only = audit.is_some_and(control::unscored);
    let mut converge_ready = !local && (ready || (stage == 3 && meta.advance));
    let (covered, coverage_ready) = if local {
        (Vec::new(), true)
    } else {
        dimension_coverage(&mut tx, conv, meta).await?
    };
    let mut closing = !local
        && meta.question_type.as_deref() == Some("wrap_up")
        && !ends_with_question(text)
        && coverage_ready
        && (converge_ready
            || (!conv.dimension_rules && conv.turn_count >= state.config.wrap_up_turn as i32));
    let mut release = claim == GenerationClaim::ReleaseWithReply && !closing;
    let saved: Option<(Uuid,)> = sqlx::query_as(concat!(
        "WITH m AS (
             INSERT INTO messages (conversation_id, role, content, rules_version, question_type,
                                   advance_reason, question_dimensions)
             SELECT $1, 'ai', $2, $3, $4, $5, $9
             WHERE (SELECT role FROM messages WHERE conversation_id = $1 AND ",
        heard_only!(),
        "       ORDER BY seq DESC LIMIT 1) = 'student'
             RETURNING id
         ), c AS (
             UPDATE conversations SET stage = $6, converge_ready = $7,
                    covered_dimensions = CASE WHEN dimension_rules THEN $10 ELSE covered_dimensions END,
                    generating_since = CASE WHEN $8 THEN NULL ELSE generating_since END
             WHERE id = $1 AND EXISTS (SELECT 1 FROM m)
         )
         SELECT id FROM m",
    ))
    .bind(conv.id)
    .bind(text)
    .bind(if let Some(context) = exploration.filter(|c| c.registry.local_autonomy) {
        let mut version = crate::exploration_store::local_rule_version(&context.registry).to_owned();
        // 結構化串流的回覆記下傳輸方式，日後比較兩種格式時分得出來
        if structured {
            version = format!("{version}+{}", crate::exploration_structured::STREAM_SCHEMA_NAME);
        }
        // 提示有沒有帶開場白也記下來
        if crate::exploration_store::has_turn_state(context) && !conv.guiding_questions.is_empty() {
            version = format!("{version}+{}", crate::chat::opening::VERSION);
        }
        // 測試環境用外部提示詞檔案時，記下這則回覆實際用的內容
        if !context.prompts.is_built_in() {
            version = format!("{version}+prompts-{}", context.prompts.version());
        }
        version
    } else if conv.dimension_rules {
        crate::chat::dimension_dialogue::version(structured).to_owned()
    } else {
        rules_version(&conv.language).to_owned()
    })
    .bind(&question_type)
    .bind(audit.or_else(|| meta.reason.as_deref().filter(|r| !control::reserved(r))))
    .bind(new_stage)
    .bind(converge_ready)
    .bind(release)
    .bind(meta.dimensions.question())
    .bind(covered)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((message_id,)) = saved else {
        return Ok(None);
    };
    if let Some(context) = exploration {
        let applied = crate::exploration_store::save(
            &mut tx,
            conv.id,
            message_id,
            context,
            if control_only {
                None
            } else {
                meta.exploration.as_ref()
            },
            text,
        )
        .await?;
        if local {
            // The server's freshly evaluated scores decide, not legacy sticky readiness
            // or the model's question_type/closing flag. Never end a rejected/replayed turn.
            closing = !managed_dialogue
                && applied.as_ref().is_some_and(|r| {
                    r.candidate == crate::argument_registry::Candidate::WrappingUp
                });
            // A turn that was not recorded, or waits for the background, is no reason to offer the end.
            converge_ready = applied.as_ref().is_some_and(|r| {
                guidance::can_end(r)
                    && (!managed_dialogue
                        || guidance::enabled(&state.config.exploration_parameters, r))
            });
            release = release && !closing;
            sqlx::query("UPDATE conversations SET converge_ready=$2 WHERE id=$1")
                .bind(conv.id)
                .bind(converge_ready)
                .execute(&mut *tx)
                .await?;
        }
    }
    let writable = match conv.classroom_id {
        Some(room) if closing => crate::classrooms::ensure_writable(&mut *tx, room)
            .await
            .is_ok(),
        _ => true,
    };
    let ended = if closing && writable {
        sqlx::query("UPDATE conversations SET generating_since = NULL WHERE id = $1")
            .bind(conv.id)
            .execute(&mut *tx)
            .await?;
        crate::summary::end_conversation(&mut tx, conv.id, state.config.generation_stale_secs())
            .await?
    } else {
        false
    };
    if local && let Some(context) = exploration {
        sqlx::query("UPDATE exploration_evaluations SET debug=jsonb_set(debug,'{actual_ended}',$3::jsonb) WHERE conversation_id=$1 AND student_message_id=$2 AND debug IS NOT NULL")
            .bind(conv.id).bind(context.student_id).bind(json!(ended)).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if ended {
        crate::summary::spawn_generation(state.clone(), conv.id, 1);
    }
    Ok(Some(Saved {
        message_id,
        suggest_end: suggest_end(
            converge_ready,
            coverage_ready,
            Some((text, question_type.as_deref())),
        ),
        question_type,
        ended,
        released: release,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_ending_in_a_question_mark_is_not_a_closing() {
        for question in [
            "你還有什麼想補充的嗎？",
            "Anything to add?",
            "你覺得呢？\n",
            "你怎麼看「這個立場」？」",
            "（你同意嗎？）",
            "She asked: \"really?\"",
        ] {
            assert!(ends_with_question(question), "{question}");
        }
        for closing in [
            "謝謝你的思考，討論到此結束。",
            "Thank you; we are done.",
            "你問「為什麼？」，我們整理了答案，到此結束。",
            "",
        ] {
            assert!(!ends_with_question(closing), "{closing}");
        }
    }

    #[test]
    fn the_end_suggestion_waits_for_coverage_and_follows_a_farewell() {
        let question = Some(("那如果只是潤飾呢？", Some("perspective")));
        // 收斂但六維還沒問完：AI 還要繼續問，不催學生結束
        assert!(!suggest_end(true, false, question));
        assert!(suggest_end(true, true, question));
        assert!(!suggest_end(false, true, question));
        // AI 已道別但條件未達、對話沒結束：要給學生結束按鈕
        let farewell = Some(("是的，對話就先到這裡，謝謝你。", Some("wrap_up")));
        assert!(suggest_end(false, false, farewell));
        // 標 wrap_up 卻仍在提問，不算道別
        assert!(!suggest_end(
            false,
            false,
            Some(("你還有什麼想補充的嗎？", Some("wrap_up")))
        ));
        assert!(!suggest_end(false, false, None));
    }
}
