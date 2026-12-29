use serde_json::{Value, json};

/// Stop asking the model for values Rust already knows or can derive from the rest of the
/// batch. `normalize` fills them in before validation, so the stored contract is unchanged.
pub(super) fn slim(exploration: &mut Value, evidence_links: bool) {
    drop_fields(
        exploration,
        &["schema_version", "progress_class", "major_change"],
    );
    if let Some(event) = exploration.pointer_mut("/properties/events/items") {
        drop_fields(event, &["previous_question_id"]);
    }
    if !evidence_links
        && let Some(ops) = exploration
            .pointer_mut("/properties/debt_operations/items/anyOf")
            .and_then(Value::as_array_mut)
    {
        for op in ops {
            drop_fields(op, &["supporting_event", "resolution_reason"]);
        }
    }
}

/// An empty record looks the same when the ledger missed something and when there was nothing to
/// record, so the model says which it was.
pub(super) fn ask_what_was_added(exploration: &mut Value) {
    exploration["properties"]["student_added"] = json!({
        "type":"string",
        "enum":["something_new","nothing_new","did_not_understand","already_asked","complaint","other"],
        "description":"What the student's latest message adds to the discussion, whether or not you recorded it. \
    Saying that your case is impossible or could never happen is a view about the topic, not a complaint, however strongly they put it: something_new the first time, nothing_new when they repeat it. \
    something_new: a position, choice, reason, condition, objection, example or thinker they had not given yet, even in a few words. \
    nothing_new: it repeats what they already said, or only agrees. \
    did_not_understand: they are lost or find the question too abstract. \
    already_asked: they say they already answered this question or were asked it before, or that it has nothing to do with the topic. \
    complaint: any other complaint about your tone, your wording or the discussion. \
    other: anything else, such as off topic, or a message that only asks for a summary, to go on or to stop."
    });
    if let Some(required) = exploration["required"].as_array_mut() {
        required.push(json!("student_added"));
    }
}

fn drop_fields(object: &mut Value, names: &[&str]) {
    if let Some(properties) = object["properties"].as_object_mut() {
        properties.retain(|name, _| !names.contains(&name.as_str()));
    }
    if let Some(required) = object["required"].as_array_mut() {
        required.retain(|name| !names.iter().any(|n| name == n));
    }
}

pub(super) fn constrain(root: &mut Value, ledger: &Value) {
    let Some(lines) = ledger["lines"].as_array() else {
        return;
    };
    let active: Vec<&str> = lines.iter().filter_map(|l| l["id"].as_str()).collect();
    let fresh = ["NEW1", "NEW2", "NEW3", "NEW4"];
    let all: Vec<&str> = active.iter().copied().chain(fresh).collect();
    let Some(e) = root.pointer_mut("/properties/exploration/properties") else {
        return;
    };
    let refs = json!({"type":"string","enum":all});
    let existing = json!({"type":"string","enum":active});
    let nullable = |v: Value| json!({"anyOf":[v,{"type":"null"}]});
    if let Some(v) = e.pointer_mut("/events/items/properties/branch") {
        *v = refs.clone();
    }
    if let Some(v) = e.pointer_mut("/next_question/anyOf/0/properties/branch") {
        *v = nullable(refs.clone());
    }
    for group in ["branch_operations", "debt_operations"] {
        if let Some(ops) = e[group]["items"]["anyOf"].as_array_mut() {
            for op in ops.iter_mut() {
                let p = &mut op["properties"];
                if p.get("reference").is_some() {
                    p["reference"] = json!({"type":"string","enum":fresh});
                    p["supersedes"] = if active.is_empty() {
                        json!({"type":"null"})
                    } else {
                        nullable(existing.clone())
                    };
                }
                for field in ["branch", "into"] {
                    if p.get(field).is_some() {
                        p[field] = refs.clone();
                    }
                }
            }
        }
    }
}

// Keep the diff reconstructable without duplicating student text in debug.
// The immutable input lives in jobs.original_batch, the candidate in evaluations.batch.
pub(super) fn changes(a: &Value, b: &Value) -> Value {
    let mut rows = Vec::new();
    fn walk(a: &Value, b: &Value, path: String, rows: &mut Vec<Value>) {
        if a == b {
            return;
        }
        match (a, b) {
            (Value::Object(x), Value::Object(y))
                if x.keys().eq(y.keys())
                    || (x.len() == y.len() && x.keys().all(|k| y.contains_key(k))) =>
            {
                for (k, v) in x {
                    walk(
                        v,
                        &y[k],
                        format!("{path}/{}", k.replace('~', "~0").replace('/', "~1")),
                        rows,
                    );
                }
            }
            (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
                for (i, v) in x.iter().enumerate() {
                    walk(v, &y[i], format!("{path}/{i}"), rows);
                }
            }
            _ => rows.push(json!(path)),
        }
    }
    walk(a, b, String::new(), &mut rows);
    Value::Array(rows)
}

// Diagnostic only. Do not insert or delete punctuation or words. Preserve
// boundaries between Latin words, numbers and signs. No Unicode NFKC folding.
#[cfg(test)]
fn surface(s: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in s.trim().chars() {
        if matches!(c, ' ' | '\t' | '\r' | '\n' | '　') {
            space = true;
            continue;
        }
        let c = match c {
            '，' => ',',
            '！' => '!',
            '？' => '?',
            '：' => ':',
            '；' => ';',
            '（' => '(',
            '）' => ')',
            c => c,
        };
        if space
            && !out.ends_with([',', '!', '?', ':', ';', '('])
            && !matches!(c, ',' | '!' | '?' | ':' | ';' | ')')
        {
            out.push(' ');
        }
        out.push(c);
        space = false;
    }
    out
}
#[cfg(test)]
pub(super) fn evidence_check(student: &str, quote: &str) -> &'static str {
    if quote.trim().is_empty() || quote.chars().count() > 500 {
        return "invalid_length";
    }
    if student.contains(quote) {
        return "exact";
    }
    if surface(student) == surface(quote) {
        "whole_message_surface_only"
    } else {
        "review_no_guess"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_evidence() {
        for q in [
            "我想負責，真的。",
            "我不想負責，真的啊。",
            "我不想負責真的。",
        ] {
            assert_eq!(evidence_check("我不想負責，真的。", q), "review_no_guess");
        }
        assert_eq!(
            evidence_check("我不想負責，真的。", "我不想負責, 真的。"),
            "whole_message_surface_only"
        );
        assert_eq!(evidence_check("no way", "noway"), "review_no_guess");
        assert_eq!(evidence_check("沒變", "沒變"), "exact");
    }
    #[test]
    fn trace_diff() {
        assert_eq!(
            changes(
                &json!({"events":[{"evidence":"甲"}]}),
                &json!({"events":[{"evidence":"乙"}]})
            ),
            json!(["/events/0/evidence"])
        );
    }
    #[test]
    fn choices() {
        let mut v = json!({"properties":{"exploration":{"properties":{"events":{"items":{"properties":{"branch":{"type":"string"}}}},"branch_operations":{"items":{"anyOf":[{"properties":{"reference":{},"supersedes":{}}}]}},"debt_operations":{"items":{"anyOf":[]}}}}}});
        constrain(&mut v, &json!({"lines":[{"id":"B2"}]}));
        assert_eq!(
            v.pointer("/properties/exploration/properties/events/items/properties/branch/enum")
                .unwrap(),
            &json!(["B2", "NEW1", "NEW2", "NEW3", "NEW4"])
        );
    }
}
