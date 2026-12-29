//! Local structured turn transport. Shape validation never substitutes for ledger validation.
use serde_json::{Value, json};

fn object(properties: Value) -> Value {
    let required: Vec<_> = properties
        .as_object()
        .expect("schema builder requires object properties")
        .keys()
        .cloned()
        .collect();
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn string() -> Value {
    json!({"type":"string"})
}
fn boolean() -> Value {
    json!({"type":"boolean"})
}
fn enumeration(values: &[&str]) -> Value {
    json!({"type":"string","enum":values})
}
fn nullable(v: Value) -> Value {
    json!({"anyOf":[v,{"type":"null"}]})
}
fn array(v: Value) -> Value {
    json!({"type":"array","items":v})
}
fn exploration_object() -> Value {
    let branch_ops = json!({"anyOf":[
        object(json!({"op":enumeration(&["ADD"]),"reference":string(),"proposition":string(),"label":string(),"evidence":string(),"supersedes":nullable(string())})),
        object(json!({"op":enumeration(&["UPDATE"]),"branch":string(),"proposition":string(),"label":string(),"evidence":string()})),
        object(json!({"op":enumeration(&["MERGE"]),"branch":string(),"into":string(),"evidence":string()})),
        object(json!({"op":enumeration(&["REVISE"]),"branch":string(),"proposition":string(),"label":string(),"evidence":string(),"invalidate_events":array(string())})),
        object(json!({"op":enumeration(&["RETRACT"]),"branch":string(),"evidence":string()}))
    ]});
    let debt_ops = json!({"anyOf":[
        object(json!({"op":enumeration(&["OPEN"]),"branch":string(),"kind":enumeration(&["NEW_TOPIC_UNCLARIFIED","REASON_MISSING","PREMISE_UNCONFIRMED","COUNTEREXAMPLE_UNANSWERED","CORE_CONTRADICTION","BOUNDARY_UNCLEAR"]),"question":string(),"evidence":string(),"source_event":string(),"critical":boolean()})),
        object(json!({"op":enumeration(&["RESOLVE"]),"debt":string(),"evidence":string(),"supporting_event":nullable(string()),"resolution_reason":nullable(string())})),
        object(json!({"op":enumeration(&["WITHDRAW"]),"debt":string(),"evidence":string()}))
    ]});
    object(json!({
        "schema_version":enumeration(&["addc-events-v0.2"]),"relation":enumeration(&["related","off_topic","uncertain"]),
        "branch_operations":array(branch_ops),"debt_operations":array(debt_ops),
        "events":array(object(json!({"branch":string(),"kind":enumeration(&["CORE_CLAIM","NEW_REASON","PREMISE_CLARIFIED","COUNTEREXAMPLE_ANSWERED","BOUNDARY_CONFIRMED","CONTRADICTION_RESOLVED"]),"proposition":string(),"evidence":string(),"previous_question_id":nullable(string())}))),
        "progress_class":enumeration(&["NEW_CORE_OR_MAJOR_BREAKTHROUGH","NEW_REASON","IMPORTANT_CLARIFICATION","MINOR_CLARIFICATION","NO_PROGRESS"]),
        "engagement":enumeration(&["answer","refusal","continue","end","ambiguous"]),
        "next_question":nullable(object(json!({"text":string(),"branch":nullable(string()),"debt":nullable(string()),"opens_topic":boolean(),"pending_label":nullable(string())}))),
        "current_topic_status":enumeration(&["open","clarified","stalled","uncertain"]),"wrapup_intent":enumeration(&["none","confirmation","closing"]),"major_change":boolean(),"context_incomplete":boolean()
    }))
}

fn question_type() -> Value {
    nullable(enumeration(&[
        "clarify",
        "reason",
        "counterexample",
        "assumption",
        "perspective",
        "wrap_up",
    ]))
}

/// 串流用的結構化回覆名稱；OpenAI 只允許英數、`-` 與 `_`。也記在提示與訊息的規則版本，供日後分辨傳輸方式。
pub const STREAM_SCHEMA_NAME: &str = "addc_turn_stream_v2";

/// 動態維度對話的結構化串流回覆：扁平物件，`reply` 排第一，學生邊收邊看到文字（與維度對話的結構化輸出同一套串流解析）；
/// 其餘欄位整段收完後交給 META 解析，exploration 再由登錄表驗證。
/// 事件的上一題 ID 可為字串：v2 以前由模型引用題目，v3 起由伺服器覆寫。
pub fn reply_schema() -> crate::ai::ReplySchema {
    crate::ai::ReplySchema {
        name: STREAM_SCHEMA_NAME.into(),
        schema: object(json!({
            "reply": string(),
            "question_type": question_type(),
            "exploration": exploration_object(),
        })),
    }
}

/// 啟用帳本修復的對話：第一個欄位先判斷這則訊息是不是在談這場討論。
pub(crate) fn ask_subject_first(schema: &mut Value) {
    use crate::ai::json_reply::{OFF_TOPIC, SUBJECT};
    let mut properties = json!({ SUBJECT: {
        "type":"string",
        "enum":["discussion", OFF_TOPIC],
        "description":"Decide this before writing the reply, from the student's latest message only. \
    something_else: it asks for or talks about something unrelated to the topic, such as code, homework, another subject or whether you can do some task. \
    discussion: everything else, including short, wrong or unclear answers, confusion, complaints, saying they already answered, saying your question is unrelated, questions about the topic or your wording, wanting a summary or to stop, and any sign of distress or danger."
    }});
    if let (Some(first), Some(rest)) = (
        properties.as_object_mut(),
        schema["properties"].as_object_mut(),
    ) {
        first.append(rest);
    }
    schema["properties"] = properties;
    if let Some(required) = schema["required"].as_array_mut() {
        required.insert(0, json!(SUBJECT));
    }
}
