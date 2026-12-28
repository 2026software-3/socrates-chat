use serde_json::Value;

// Compare whole sentences only. Never delete negation, words, digits or operators.
fn folded(s: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for ch in s.trim().chars() {
        if ch.is_whitespace() {
            gap = true;
            continue;
        }
        if gap && ch.is_ascii_alphanumeric() && out.ends_with(|c: char| c.is_ascii_alphanumeric()) {
            out.push(' ');
        }
        gap = false;
        out.push(match ch {
            '？' => '?',
            '，' => ',',
            '：' => ':',
            '！' => '!',
            '。' => '.',
            '「' | '」' | '“' | '”' => '"',
            '『' | '』' | '‘' | '’' => '\'',
            other => other,
        });
    }
    out
}

pub(super) fn local(raw: &Value, reply: &str) -> Option<Value> {
    let q = raw.pointer("/next_question/text")?.as_str()?;
    if q.trim().is_empty() || q.chars().count() > 500 || reply.contains(q) {
        return None;
    }
    let key = folded(q);
    let key = key.strip_suffix('?').unwrap_or(&key);
    if !key.chars().any(char::is_alphanumeric) {
        return None;
    }
    let mut hits = reply
        .split_inclusive(['。', '！', '!', '？', '?', '\n'])
        .map(str::trim)
        .filter(|s| {
            s.ends_with(['？', '?'])
                && s.chars().count() <= 500
                && folded(s).strip_suffix('?') == Some(key)
        });
    let exact = hits.next()?;
    if hits.next().is_some() {
        return None;
    }
    let mut v = raw.clone();
    v["next_question"]["text"] = Value::String(exact.into());
    Some(v)
}

// Only these existing scalar references may be replaced. No array/object edits.
pub(super) fn paths(reason: &str, b: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |p: String| {
        if b.pointer(&p).is_some_and(Value::is_string) {
            out.push(p)
        }
    };
    match reason {
        "question_reply_mismatch" => add("/next_question/text".into()),
        "unknown_target_debt" => add("/next_question/debt".into()),
        "missing_pending_label" => return vec!["/next_question/pending_label".into()],
        "unknown_branch" | "question_branch_mismatch" => add("/next_question/branch".into()),
        _ => {}
    }
    for group in ["events", "branch_operations", "debt_operations"] {
        for (i, op) in b[group].as_array().into_iter().flatten().enumerate() {
            let k = match reason {
                "unknown_source_event" if group == "debt_operations" && op["op"] == "OPEN" => {
                    "source_event"
                }
                "unknown_branch" => {
                    add(format!("/{group}/{i}/into"));
                    "branch"
                }
                "unknown_debt" if group == "debt_operations" => "debt",
                "unknown_event" if group == "debt_operations" => "supporting_event",
                _ => continue,
            };
            add(format!("/{group}/{i}/{k}"));
        }
    }
    out
}

pub(super) fn merge(b: &Value, allowed: &[String], answer: &Value, reply: &str) -> Option<Value> {
    let mut v = b.clone();
    let path = answer.get("path")?.as_str()?;
    if !allowed.iter().any(|p| p == path) || answer.as_object()?.len() != 2 {
        return None;
    }
    let value = answer.get("value")?.as_str()?;
    if value.trim().is_empty() || value.chars().count() > 500 {
        return None;
    }
    if path == "/next_question/text"
        && (!reply.contains(value)
            || !value.ends_with(['?', '？'])
            || !value.chars().any(char::is_alphanumeric)
            || !reply.trim_end().ends_with(value)
            || !reply
                .trim_end()
                .strip_suffix(value)?
                .trim_end()
                .ends_with(['。', '!', '！', '?', '？', '：', ':', '.'])
                && reply.trim() != value)
    {
        return None;
    }
    let slot = v.pointer_mut(path)?;
    if *slot == value {
        return None;
    }
    *slot = Value::String(value.into());
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample() -> Value {
        json!({"next_question":{"text":"你同意嗎?","branch":"B1"},"events":[{"evidence":"原文"}],"debt_operations":[{"op":"OPEN","source_event":"E9"}]})
    }
    #[test]
    fn punctuation_only() {
        let mut v = sample();
        let got = local(&v, "前提。你 同意嗎？").unwrap();
        v["next_question"]["text"] = json!("你 同意嗎？");
        assert_eq!(v, got);
    }
    #[test]
    fn never_guess() {
        for s in [
            "你不同意嗎？",
            "你同意嗎？你同意嗎？",
            "你同意嗎",
            "你同意嗎?",
        ] {
            assert!(local(&sample(), s).is_none());
        }
        assert_ne!(folded("no way"), folded("noway"));
    }
    #[test]
    fn locked_fields() {
        let b = sample();
        let p = paths("unknown_source_event", &b);
        for bad in [
            json!({"path":"/events/0/evidence","value":"fake"}),
            json!({"path":"/debt_operations/0/source_event","value":"E1","extra":1}),
            json!({"path":"/next_question/text","value":"Why?"}),
        ] {
            assert!(merge(&b, &p, &bad, "Why?").is_none());
        }
        let fixed = merge(&b, &p, &json!({"path":p[0],"value":"event:0"}), "").unwrap();
        let mut expected = b;
        expected["debt_operations"][0]["source_event"] = json!("event:0");
        assert_eq!(fixed, expected);
    }
    #[test]
    fn debt_patch_preserves_evidence() {
        let mut original = sample();
        original["next_question"]["debt"] = json!("debt:99");
        let allowed = paths("unknown_target_debt", &original);
        let result = merge(
            &original,
            &allowed,
            &json!({"path":"/next_question/debt","value":"debt:0"}),
            "Why?",
        )
        .unwrap();
        original["next_question"]["debt"] = json!("debt:0");
        assert_eq!(result, original);
    }
    #[test]
    fn branch_scope_only() {
        let b = sample();
        let allowed = paths("unknown_branch", &b);
        assert_eq!(allowed, vec!["/next_question/branch"]);
        assert!(
            merge(
                &b,
                &allowed,
                &json!({"path":"/debt_operations/0/source_event","value":"E1"}),
                ""
            )
            .is_none()
        );
    }
    #[test]
    fn no_suffix_trick() {
        let b = sample();
        let p = paths("question_reply_mismatch", &b);
        let a = json!({"path":p[0],"value":"同意嗎？"});
        assert!(merge(&b, &p, &a, "你不同意嗎？").is_none());
    }
}

// Called only after the unmodified batch fails question binding. Do not convert a
// different question into a new obligation, or mark an old one answered.
pub(super) fn delivered(
    raw: &Value,
    reply: &str,
    previous: Option<&str>,
) -> Option<(Value, &'static str)> {
    let text = reply.trim();
    if !text.ends_with(['?', '？'])
        || text.matches(['?', '？']).count() != 1
        || text.chars().count() > 500
        || !text.chars().any(char::is_alphanumeric)
    {
        return None;
    }
    let repeated = previous.is_some_and(|p| folded(p) == folded(text));
    let q = &raw["next_question"];
    let ops = raw["debt_operations"].as_array()?;
    let opens: Vec<_> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| op["op"] == "OPEN")
        .collect();
    let mut next = raw.clone();
    // Only a directly referenced, same-line, single OPEN can be removed.
    // No other operation can refer to a newly opened debt by index.
    let linked = match opens.as_slice() {
        [] => None,
        [(i, op)]
            if q["debt"].as_str() == Some(format!("debt:{i}").as_str())
                && q["branch"].is_string()
                && q["branch"] == op["branch"] =>
        {
            Some(*i)
        }
        _ => return None,
    };
    if !repeated && let Some(v) = local(raw, reply) {
        if let Some(i) = linked {
            let question = ops[i]["question"].as_str()?;
            let matches =
                |s: &str| folded(s).trim_end_matches('?') == folded(question).trim_end_matches('?');
            if matches(v["next_question"]["text"].as_str()?) {
                let mut v = v;
                v["debt_operations"][i]["question"] = v["next_question"]["text"].clone();
                return Some((v, "local_text"));
            }
        } else if q["debt"].is_null() {
            return Some((v, "local_text"));
        }
    }
    if let Some(i) = linked {
        next["debt_operations"].as_array_mut()?.remove(i);
    }
    next["next_question"] = serde_json::json!({"text":text,"branch":null,"debt":null,
        "opens_topic":false,"pending_label":"unclassified"});
    Some((
        next,
        if repeated {
            "local_repeat_unbound"
        } else {
            "local_unbound"
        },
    ))
}

#[cfg(test)]
mod binding_tests {
    use super::*;
    use serde_json::json;
    fn input() -> Value {
        json!({"next_question":{"text":"定義是什麼？","branch":"B1","debt":"debt:1","pending_label":"boundary"},
            "events":[{"evidence":"學生原文"}],
            "debt_operations":[{"op":"RESOLVE","debt":"D1"},{"op":"OPEN","branch":"B1","question":"定義是什麼？","source_event":"event:0"}]})
    }
    #[test]
    fn different_intent_only_keeps_observed_text() {
        let b = input();
        let (v, m) = delivered(&b, "這是同一個理由嗎？", None).unwrap();
        assert_eq!(m, "local_unbound");
        assert_eq!(v["events"], b["events"]);
        assert_eq!(v["debt_operations"], json!([b["debt_operations"][0]]));
        assert_eq!(v["next_question"]["text"], "這是同一個理由嗎？");
        assert!(v["next_question"]["branch"].is_null() && v["next_question"]["debt"].is_null());
    }
    #[test]
    fn repeat_does_not_open_another_branch_debt() {
        let mut b = input();
        b["debt_operations"][1]["question"] = json!("怎麼同時成立？");
        let (v, m) = delivered(&b, "怎麼同時成立？", Some("怎麼同時成立?")).unwrap();
        assert_eq!(m, "local_repeat_unbound");
        assert_eq!(v["debt_operations"].as_array().unwrap().len(), 1);
    }
    #[test]
    fn ambiguous_binding_not_guessed() {
        let mut b = input();
        for reply in ["好。", "哪個？誰？", "？"] {
            assert!(delivered(&b, reply, None).is_none());
        }
        b["next_question"]["branch"] = json!("B2");
        assert!(delivered(&b, "真的嗎？", None).is_none());
        b["debt_operations"][0]["op"] = json!("OPEN");
        assert!(delivered(&b, "真的嗎？", None).is_none());
    }
    #[test]
    fn existing_debt_never_resolved_by_repair() {
        let mut b = input();
        b["debt_operations"] = json!([]);
        b["next_question"]["debt"] = json!("D1");
        let (v, _) = delivered(&b, "你會負責嗎？", None).unwrap();
        assert_eq!(v["debt_operations"], json!([]));
        assert!(v["next_question"]["debt"].is_null());
    }
    #[test]
    fn consistent_punctuation_preserves_link() {
        let (v, m) = delivered(&input(), "定義是什麼?", None).unwrap();
        assert_eq!(m, "local_text");
        assert_eq!(v["next_question"]["debt"], "debt:1");
        assert_eq!(v["debt_operations"][1]["question"], "定義是什麼?");
    }
}

// Only called for a server-audited wrap without a question and a current snapshot.
// Preserve all student evidence and all pre-existing debts. Normal validation still runs.
pub(super) fn without_phantom_question(raw: &Value, reply: &str) -> Option<Value> {
    if reply.trim().is_empty()
        || reply.contains(['?', '？', '¿'])
        || !reply.trim_end().ends_with(['。', '.', '!', '！'])
        || raw["wrapup_intent"] != "closing"
        || raw["engagement"] != "answer"
        || raw["context_incomplete"] != false
        || raw["relation"] != "related"
    {
        return None;
    }
    let q = &raw["next_question"];
    let text = q["text"].as_str()?.trim();
    if text.is_empty() || reply.contains(text) {
        return None;
    }
    let ops = raw["debt_operations"].as_array()?;
    let mut v = raw.clone();
    match ops.as_slice() {
        [] if q.get("debt")?.is_null() => {}
        [op] if op["op"] == "OPEN"
            && op["critical"] == false
            && op["kind"] != "CORE_CONTRADICTION"
            && q["debt"] == "debt:0"
            && q["branch"].is_string()
            && q["branch"] == op["branch"]
            && op["question"] == q["text"] =>
        {
            v["debt_operations"] = Value::Array(Vec::new());
        }
        _ => return None,
    }
    v["next_question"] = Value::Null;
    Some(v)
}

#[cfg(test)]
mod wrap_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_only_undelivered_question_and_its_single_noncritical_open() {
        let mut b = json!({"engagement":"answer","wrapup_intent":"closing","relation":"related",
            "context_incomplete":false,"events":[{"evidence":"對"}],
            "next_question":{"text":"為何？","branch":"B1","debt":"debt:0"},
            "debt_operations":[{"op":"OPEN","kind":"REASON_MISSING","branch":"B1",
                "question":"為何？","critical":false}]});
        let fix = |v: &Value| without_phantom_question(v, "已整理。");
        let v = fix(&b).unwrap();
        assert_eq!(v["events"], b["events"]);
        assert!(v["next_question"].is_null());
        assert_eq!(v["debt_operations"], json!([]));
        assert!(without_phantom_question(&b, "還有嗎？謝謝。").is_none());
        b["debt_operations"][0]["critical"] = json!(true);
        assert!(fix(&b).is_none());
        b["debt_operations"] = json!([{"op":"RESOLVE"}]);
        assert!(fix(&b).is_none());
        b["debt_operations"] = json!([]);
        b["next_question"]["debt"] = json!("D1");
        assert!(fix(&b).is_none());
        b["next_question"]["debt"] = Value::Null;
        assert!(fix(&b).is_some());
        b["context_incomplete"] = json!(true);
        assert!(fix(&b).is_none());
    }
}
