//! 動態維度提示的離線對話模擬器（2026-12-20，#801）。
//!
//! 用正式的提示組裝（`local_prompt`、附加段、結構化傳輸）、帳本驗證與評分，
//! 不連資料庫，也不呼叫 AI：模型呼叫與扮演學生交給外部腳本（`scripts/addc-sim/`），
//! 兩邊透過 stdin／stdout 一行一個 JSON 交換。每個請求回一行 JSON；錯誤回 `{"error": "..."}`。
//!
//! - `{"cmd":"new","id":"s1","version":"addc-socratic-v3","language":"zh-TW","title":"...","parameters":{...}}`
//! - `{"cmd":"request","id":"s1","history":[{"role":"student"|"ai","content":"..."}]}`：最後一則必須是學生；
//!   回 `{"system","messages","schema","schema_name"}`，照正式環境的結構化串流組成。
//! - `{"cmd":"apply","id":"s1","reply":"...","exploration":{...}|null}`：照 `exploration_store::save` 驗證並更新帳本，
//!   回 `{"accepted","reason","candidate","ended","f","h"}`；`ended` 是伺服器這回合會不會結束對話。
use serde_json::{Value, json};
use socrates_chat_backend::{
    ai::{AiRequest, ChatRole, ChatTurn},
    argument_registry::{Candidate, Registry, TurnEvidence},
    chat::dimension_dialogue::note_tag,
    dialogue_scoring::Parameters,
    exploration_store::{
        Context, aspect_guard, attach_turn_state, bind_rejected_question, closing_guard,
        context_complete, honor_offered_close, local_prompt_parts, loop_guard, parse_batch,
        structured_transport,
    },
    exploration_structured::reply_schema,
};
use std::{
    collections::HashMap,
    io::{BufRead, Write},
};
use uuid::Uuid;

struct Session {
    conversation: Uuid,
    version: String,
    language: String,
    title: String,
    registry: Registry,
    student: Option<(Uuid, String)>,
}

fn context(s: &Session) -> Result<Context, String> {
    let (student_id, student_text) = s.student.clone().ok_or("no pending student message")?;
    Ok(Context {
        prompts: socrates_chat_backend::exploration_socratic::prompts::Prompts::built_in(),
        prompt_version: s.version.clone(),
        registry: s.registry.clone(),
        student_id,
        student_text,
        previous_question_heard: true,
    })
}

fn new_session(v: &Value) -> Result<Session, String> {
    let parameters: Parameters =
        serde_json::from_value(v["parameters"].clone()).map_err(|e| e.to_string())?;
    let mut registry = Registry::new(parameters).map_err(str::to_owned)?;
    registry.local_autonomy = true;
    Ok(Session {
        conversation: Uuid::new_v4(),
        version: v["version"].as_str().ok_or("version")?.to_owned(),
        language: v["language"].as_str().unwrap_or("zh-TW").to_owned(),
        title: v["title"].as_str().ok_or("title")?.to_owned(),
        registry,
        student: None,
    })
}

fn request(s: &mut Session, v: &Value) -> Result<Value, String> {
    let history = v["history"].as_array().ok_or("history")?;
    let last = history.last().ok_or("empty history")?;
    if last["role"] != "student" {
        return Err("the last message must be the student's".into());
    }
    let text = last["content"].as_str().ok_or("content")?.to_owned();
    s.student = Some((Uuid::new_v4(), text));
    let c = context(s)?;
    let parts = local_prompt_parts(&c, &s.title, &s.language);
    let mut system = parts.system;
    for extra in [loop_guard(&c), aspect_guard(&c), closing_guard(&c)]
        .into_iter()
        .flatten()
    {
        system.push_str(&extra);
    }
    let messages: Vec<ChatTurn> = history
        .iter()
        .map(|m| ChatTurn {
            role: ChatRole::from_db_role(m["role"].as_str().unwrap_or_default()),
            content: m["content"].as_str().unwrap_or_default().to_owned(),
        })
        .collect();
    let tag = note_tag(s.conversation, &messages);
    let mut req = AiRequest {
        system: structured_transport(&system),
        messages,
    };
    if let Some(turn_state) = &parts.turn_state {
        attach_turn_state(&mut req, turn_state, &tag);
    }
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            let role = match m.role {
                ChatRole::User => "user",
                ChatRole::Assistant => "assistant",
            };
            json!({"role": role, "content": m.content})
        })
        .collect();
    let schema = reply_schema(false);
    Ok(
        json!({"system": req.system, "messages": messages, "schema": schema.schema, "schema_name": schema.name}),
    )
}

fn apply(s: &mut Session, v: &Value) -> Result<Value, String> {
    let c = context(s)?;
    let reply = v["reply"].as_str().ok_or("reply")?;
    let raw = v.get("exploration").filter(|e| !e.is_null());
    let mut registry = s.registry.clone();
    let batch = if !context_complete(&c.registry) {
        Err("context_budget_incomplete")
    } else {
        raw.ok_or("missing_metadata")
            .and_then(|value| parse_batch(&c, value))
    };
    let mut result = batch.as_ref().map_err(|e| *e).and_then(|batch| {
        registry.apply(
            batch,
            TurnEvidence {
                student_id: c.student_id,
                student_text: &c.student_text,
                reply_text: reply,
                previous_question_heard: true,
            },
        )
    });
    if let (Ok(batch), Ok(evaluation)) = (batch.as_ref(), result.as_mut()) {
        honor_offered_close(&c, batch, &mut registry, evaluation);
    }
    let reason = result
        .as_ref()
        .map(|e| e.reason.clone())
        .unwrap_or_else(|e| (*e).to_owned());
    let accepted = result.is_ok();
    registry.revision = c.registry.revision + 1;
    if !accepted {
        registry.partial = true;
        registry.rejected_turns += 1;
        bind_rejected_question(
            &mut registry,
            batch.as_ref().ok(),
            c.student_id,
            reply,
            true,
            &reason,
        );
    }
    registry.record_delivered_reply(Uuid::new_v4(), c.student_id, reply, accepted);
    let ended = accepted && registry.candidate == Candidate::WrappingUp;
    let out = json!({
        "accepted": accepted, "reason": reason, "candidate": registry.candidate,
        "ended": ended, "f": registry.scores.f, "h": registry.scores.h,
    });
    s.registry = registry;
    s.student = None;
    Ok(out)
}

fn main() {
    let mut sessions: HashMap<String, Session> = HashMap::new();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let out = (|| -> Result<Value, String> {
            let v: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            let id = v["id"].as_str().ok_or("id")?.to_owned();
            match v["cmd"].as_str() {
                Some("new") => {
                    sessions.insert(id, new_session(&v)?);
                    Ok(json!({"ok": true}))
                }
                Some("request") => request(sessions.get_mut(&id).ok_or("unknown id")?, &v),
                Some("apply") => apply(sessions.get_mut(&id).ok_or("unknown id")?, &v),
                _ => Err("unknown cmd".into()),
            }
        })()
        .unwrap_or_else(|e| json!({ "error": e }));
        if writeln!(stdout, "{out}")
            .and_then(|()| stdout.flush())
            .is_err()
        {
            break;
        }
    }
}
