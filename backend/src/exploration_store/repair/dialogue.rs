//! R3.4 projection. The full ledger remains available to the validator and repair worker.
use serde_json::{Value, json};

pub(super) fn index(ledger: &Value) -> Value {
    let mut out = json!({"schema_version":ledger["schema_version"]});
    for (group, fields) in [
        ("lines", &["id"][..]),
        ("events", &["id", "line", "evidence"][..]),
        ("open_debts", &["id", "line", "required_events"][..]),
        ("superseded_lines_read_only", &["id", "replaced_by"][..]),
    ] {
        let list: Vec<_> = ledger[group]
            .as_array()
            .into_iter()
            .flatten()
            .map(|entry| {
                let mut row = json!({});
                for field in fields {
                    if let Some(v) = entry.get(*field) {
                        row[*field] = v.clone();
                    }
                }
                row
            })
            .collect();
        out[group] = Value::Array(list);
    }
    let q = &ledger["pending_question"];
    out["pending_question"] = if q.is_object() {
        json!({"id":q["id"],"branch":q["branch"],"debt":q["debt"]})
    } else {
        Value::Null
    };
    out
}

// This is a conservative review gate, not an entailment detector. Do not
// let question repair strip a suspicious OPEN and credit its source silently.
pub(crate) fn review(b: &Value, student: &str) -> Option<&'static str> {
    for op in b["debt_operations"].as_array().into_iter().flatten() {
        if op["op"] != "OPEN" || op["kind"] != "CORE_CONTRADICTION" {
            continue;
        }
        let Some(e) = op["source_event"]
            .as_str()
            .and_then(|s| s.strip_prefix("event:"))
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|i| b["events"].get(i))
        else {
            continue;
        };
        if e["branch"] != op["branch"] {
            continue;
        }
        if e["kind"] == "CONTRADICTION_RESOLVED" && e["evidence"] == op["evidence"] {
            return Some("review_conflict_same_evidence");
        }
        if e["kind"] == "CORE_CLAIM"
            && b["branch_operations"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|a| {
                    a["op"] == "ADD"
                        && a["reference"] == e["branch"]
                        && [a, e].iter().any(|item| {
                            item["proposition"]
                                .as_str()
                                .is_some_and(|s| !student.contains(s))
                        })
                })
        {
            return Some("review_new_conflict_paraphrase");
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_model_claim_or_debt_text_in_index() {
        let raw = json!({"lines":[{"id":"B1","claim":"INVERTED","label":"INVERTED"}],
            "events":[{"id":"E1","line":"B1","proposition":"INVERTED","evidence":"我沒有動手"}],
            "open_debts":[{"id":"D1","line":"B1","question":"INVERTED","kind":"CORE_CONTRADICTION","required_events":["CONTRADICTION_RESOLVED"]}],
            "pending_question":{"id":"Q1","text":"INVERTED","debt":"D1","pending_label":"INVERTED"},
            "superseded_lines_read_only":[{"id":"B2","claim":"INVERTED"}]});
        let data = index(&raw);
        assert!(!data.to_string().contains("INVERTED"));
        assert_eq!(data["events"][0]["evidence"], "我沒有動手");
        assert_eq!(data["pending_question"]["debt"], "D1");
        assert_eq!(data["lines"][0]["id"], "B1");
    }
    fn conflict() -> Value {
        json!({"branch_operations":[{"op":"ADD","reference":"NEW1","proposition":"即使沒有動手，只要沒有選擇救人也不算什麼都沒做"}],
        "events":[{"kind":"CORE_CLAIM","branch":"NEW1","proposition":"即使沒有動手，只要沒有選擇救人也不算什麼都沒做","evidence":"我沒有動手，我什麼事都沒有做"}],
        "debt_operations":[{"op":"OPEN","branch":"NEW1","kind":"CORE_CONTRADICTION","source_event":"event:0","evidence":"我沒有動手，我什麼事都沒有做"}]})
    }
    #[test]
    fn unverified_new_conflict_is_not_credited() {
        let mut b = conflict();
        let text = "我沒有動手，我什麼事都沒有做";
        assert_eq!(review(&b, text), Some("review_new_conflict_paraphrase"));
        b["events"][0]["proposition"] = json!(text);
        b["branch_operations"][0]["proposition"] = json!(text);
        assert_eq!(review(&b, text), None);
    }
    #[test]
    fn resolution_cannot_source_conflict_on_same_quote_without_review() {
        let mut b = conflict();
        b["events"][0]["kind"] = json!("CONTRADICTION_RESOLVED");
        assert_eq!(review(&b, ""), Some("review_conflict_same_evidence"));
        b["debt_operations"][0]["evidence"] = json!("另一件事");
        assert_eq!(review(&b, ""), None);
    }
    #[test]
    fn ordinary_repair_still_allowed() {
        let mut b = conflict();
        b["debt_operations"][0]["kind"] = json!("REASON_MISSING");
        assert_eq!(review(&b, ""), None);
    }
}
