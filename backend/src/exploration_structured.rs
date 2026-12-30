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

/// 寫回覆之前先填的第二個欄位：學生先前說過、和這則訊息不能同時成立的話。只寫在規則裡時，
/// 學生自己露出的矛盾會被收尾或新情境蓋過去（2026-12-29 實測）。
const CANNOT_BOTH_HOLD: &str = "cannot_both_hold";

/// 寫回覆之前先填的第三個欄位：這一題要弄清楚什麼。提醒清單放在提示最後也擋不住，
/// 模型換了情境還是問同一題（2026-12-29 實測），所以先寫下來和問過的題目比。
const QUESTION_FINDS_OUT: &str = "question_finds_out";

/// 啟用帳本修復的對話：先判斷這則訊息是不是在談這場討論、和先前說的話合不合，再寫回覆。
pub(crate) fn ask_subject_first(schema: &mut Value) {
    use crate::ai::json_reply::{SUBJECT, Subject};
    let mut properties = json!({ SUBJECT: {
        "type":"string",
        "enum":Subject::ALL.map(Subject::name),
        "description":"Decide this before writing the reply, from what the student's latest message means after your previous message, never from single words. Take the first that fits. \
    own_safety: the student says or hints that they themselves want to die or hurt themselves, or are in danger, even in passing or together with another request. Joking exaggeration about an ordinary annoyance, such as being killed by homework or dying of boredom, is not this when the rest of the message goes on normally; choose discussion for it. Laughing does not cancel a real sign, such as life having no meaning, not wanting to be here, a plan, or the same thing said again. \
    unclear_safety: it brings up suicide or self-harm so abruptly, often as a bare word that answers nothing you asked, that it could be the subject or could be about themselves; or you cannot tell whether it was only an exaggeration. \
    something_else: it asks for or talks about something unrelated to the topic, such as code, homework, another subject or whether you can do some task. \
    discussion: everything else, including short, wrong or unclear answers, confusion, complaints, saying they already answered, saying your question is unrelated, questions about the topic or your wording, wanting a summary or to stop, other distress, and suicide, death or euthanasia as a subject, in an argument or about a person in an example."
    }, CANNOT_BOTH_HOLD: {
        "type":["string","null"],
        "description":"Decide this before writing the reply too. Take the reason or rule the student gave earlier and apply it to what they say or judge now, with the facts of the case they are judging. If it gives the opposite result, copy the earlier words exactly from the student's own message. Otherwise null. \
    Null as well when they add a condition or an exception, say that they changed their mind, are unsure, joke, complain or did not understand; when the two only conflict if you guess what they mean; and when you already asked them about this pair. Most messages conflict with nothing."
    }, QUESTION_FINDS_OUT: {
        "type":["string","null"],
        "description":"Decide this last before writing the reply. In at most 15 words, without a name or a scene: the one thing about the student's view that your question will find out. First go through every question you have asked so far, above all those under USED UP QUESTIONS. If one of them already found this out, or would be answered the same way, choose something else: what follows from their answers, what they say matters to them, or a part of what they said that you have not taken up. New people, objects or clues do not make it something else. The only exceptions: they did not understand your last question, or they asked for a summary without answering it. The reply then asks this one thing and nothing more, in a single question. Null when the reply asks nothing."
    }});
    if let (Some(first), Some(rest)) = (
        properties.as_object_mut(),
        schema["properties"].as_object_mut(),
    ) {
        first.append(rest);
    }
    schema["properties"] = properties;
    if let Some(required) = schema["required"].as_array_mut() {
        required.splice(
            0..0,
            [SUBJECT, CANNOT_BOTH_HOLD, QUESTION_FINDS_OUT].map(|field| json!(field)),
        );
    }
}
