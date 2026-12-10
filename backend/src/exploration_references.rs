//! Local model transport references. Exact aliases only; the stored ledger always keeps UUIDs.
use crate::argument_registry::Registry;
use serde_json::Value;
use std::collections::BTreeMap;

pub struct LocalReferences {
    encode: BTreeMap<String, String>,
    decode: BTreeMap<String, String>,
}
impl LocalReferences {
    pub fn new(registry: &Registry) -> Self {
        let mut encode = BTreeMap::new();
        for (prefix, ids) in [
            (
                "B",
                registry
                    .branches
                    .iter()
                    .map(|b| b.id.clone())
                    .collect::<Vec<_>>(),
            ),
            ("E", registry.events.iter().map(|e| e.id.clone()).collect()),
            ("D", registry.debts.iter().map(|d| d.id.clone()).collect()),
            (
                "Q",
                registry
                    .pending_question
                    .iter()
                    .map(|q| q.id.clone())
                    .collect(),
            ),
        ] {
            for (index, id) in ids.into_iter().enumerate() {
                encode.insert(id, format!("{prefix}{}", index + 1));
            }
        }
        let decode = encode
            .iter()
            .map(|(id, alias)| (alias.clone(), id.clone()))
            .collect();
        Self { encode, decode }
    }
    fn encode_id(&self, value: &mut String) {
        if let Some(alias) = self.encode.get(value) {
            *value = alias.clone();
        }
    }
    pub fn prompt_registry(&self, registry: &Registry) -> Registry {
        let mut r = registry.clone();
        for b in &mut r.branches {
            self.encode_id(&mut b.id);
            if let Some(by) = &mut b.superseded_by {
                self.encode_id(by);
            }
        }
        for e in &mut r.events {
            self.encode_id(&mut e.id);
            self.encode_id(&mut e.branch);
            if let Some(q) = &mut e.question_id {
                self.encode_id(q);
            }
        }
        for d in &mut r.debts {
            self.encode_id(&mut d.id);
            self.encode_id(&mut d.branch);
            self.encode_id(&mut d.source_event_id);
        }
        if let Some(id) = &mut r.active_topic_id {
            self.encode_id(id);
        }
        if let Some(q) = &mut r.pending_question {
            self.encode_id(&mut q.id);
            if let Some(b) = &mut q.branch {
                self.encode_id(b);
            }
            if let Some(d) = &mut q.debt {
                self.encode_id(d);
            }
        }
        if let Some(state) = &mut r.strategy
            && let Some(a) = &mut state.analysis
        {
            a.map_references(|s| self.encode.get(s).cloned().unwrap_or_else(|| s.into()));
        }
        r
    }
    /// Rewrite reference fields only. Never alter evidence, questions, labels or propositions.
    pub fn decode(&self, value: &mut Value) {
        match value {
            Value::Array(items) => {
                for item in items {
                    self.decode(item);
                }
            }
            Value::Object(fields) => {
                for (key, item) in fields {
                    if [
                        "branch",
                        "into",
                        "debt",
                        "source_event",
                        "supporting_event",
                        "axis_id",
                        "debt_id",
                        "prior_event",
                        "confirmed_event",
                        "previous_question_id",
                        "reference",
                        "supersedes",
                    ]
                    .contains(&key.as_str())
                    {
                        if let Some(id) = item.as_str().and_then(|s| self.decode.get(s)) {
                            *item = Value::String(id.clone());
                        }
                    } else if key == "invalidate_events" || key == "evidence_refs" {
                        if let Some(items) = item.as_array_mut() {
                            for item in items {
                                if let Some(id) = item.as_str().and_then(|s| self.decode.get(s)) {
                                    *item = Value::String(id.clone());
                                }
                            }
                        }
                    } else {
                        self.decode(item);
                    }
                }
            }
            _ => {}
        }
    }
}
