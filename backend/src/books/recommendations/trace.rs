//! Opt-in, local-only JSONL diagnostics. Never serialize requests or raw AI responses.
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs::{self, File, OpenOptions},
    future::Future,
    io::{self, Write},
    path::Path,
    time::Instant,
};
use uuid::Uuid;

use super::{Edition, Recommendation, store};

tokio::task_local! { static ACTIVE: RefCell<Option<Recorder>>; }
tokio::task_local! { pub(super) static PROPOSAL_INDEX: usize; }

struct Recorder {
    file: Option<File>,
    start: Instant,
    sequence: u64,
    details: Vec<usize>,
}

fn open(dir: &Path, conversation: Uuid, attempt: i64) -> io::Result<Recorder> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    let metadata = fs::symlink_metadata(dir)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::other("not a private directory"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    let path = dir.join(format!(
        "{conversation}-attempt-{attempt}-{}.jsonl",
        Uuid::new_v4()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(Recorder {
        file: Some(options.open(path)?),
        start: Instant::now(),
        sequence: 0,
        details: Vec::new(),
    })
}

/// Only allowlisted metadata is passed here; additionally mask recognized PII and bound strings.
/// A whole UUID is an identifier, never personal data; masking it would drop run ids whose
/// digit runs happen to look like a phone number.
fn sanitize(value: &mut Value) {
    match value {
        Value::String(s) if Uuid::try_parse(s).is_ok() => {}
        Value::String(s) => *s = crate::ai::pii::mask(s.chars().take(600).collect()),
        Value::Array(a) => {
            for v in a {
                sanitize(v);
            }
        }
        Value::Object(o) => {
            for v in o.values_mut() {
                sanitize(v);
            }
        }
        _ => {}
    }
}

pub(crate) fn enabled() -> bool {
    ACTIVE
        .try_with(|r| r.borrow().as_ref().is_some_and(|r| r.file.is_some()))
        .unwrap_or(false)
}

/// Durations may overlap. An unfinished provider request was dropped (e.g. outer timeout).
pub(crate) struct Timer {
    start: Option<Instant>,
    name: &'static str,
    provider: Option<&'static str>,
    outcome: &'static str,
}

pub(crate) fn stage(name: &'static str) -> Timer {
    Timer {
        start: enabled().then(Instant::now),
        name,
        provider: None,
        outcome: "cancelled",
    }
}

impl Timer {
    pub(crate) fn request(provider: &'static str, operation: &'static str) -> Self {
        let mut timer = stage(operation);
        timer.provider = Some(provider);
        timer
    }

    pub(crate) fn finish(mut self, success: bool) {
        self.outcome = if success { "ok" } else { "error" };
    }
}

pub(super) fn register_proposals(count: usize) {
    let _ = ACTIVE.try_with(|active| {
        if let Some(r) = active.borrow_mut().as_mut() {
            r.details.resize(count, 0);
        }
    });
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            let ms = start.elapsed().as_millis();
            if self.provider == Some("google_books")
                && self.name == "detail"
                && let Ok(i) = PROPOSAL_INDEX.try_with(|i| *i)
            {
                let _ = ACTIVE.try_with(|active| {
                    if let Some(count) = active
                        .borrow_mut()
                        .as_mut()
                        .and_then(|r| r.details.get_mut(i))
                    {
                        *count += 1;
                    }
                });
            }
            match self.provider {
                Some(provider) => record(
                    "provider_request",
                    json!({"provider":provider,"operation":self.name,"proposal_index":PROPOSAL_INDEX.try_with(|i|*i).ok(),"duration_ms":ms,"outcome":self.outcome}),
                ),
                None => record("stage", json!({"name":self.name,"duration_ms":ms})),
            }
        }
    }
}

pub(crate) fn record(event: &'static str, mut data: Value) {
    let _ = ACTIVE.try_with(|active| {
        let mut active = active.borrow_mut();
        let Some(recorder) = active.as_mut() else {return;};
        let Some(file) = recorder.file.as_mut() else {return;};
        sanitize(&mut data);
        recorder.sequence += 1;
        let entry = json!({"sequence":recorder.sequence,"at":chrono::Utc::now(),"elapsed_ms":recorder.start.elapsed().as_millis(),"event":event,"data":data});
        let result = serde_json::to_vec(&entry).map_err(io::Error::other).and_then(|mut bytes| {
            bytes.push(b'\n'); file.write_all(&bytes)?; file.flush()
        });
        if result.is_err() {
            recorder.file = None;
            tracing::warn!("local recommendation diagnostics write failed; recording disabled for this run");
        }
    });
}

pub(super) async fn scope(
    dir: Option<&Path>,
    id: Uuid,
    attempt: i64,
    future: impl Future<Output = ()>,
) {
    let recorder = dir.and_then(|dir| match open(dir, id, attempt) {
        Ok(r) => Some(r),
        Err(_) => {
            tracing::warn!("local recommendation diagnostics unavailable");
            None
        }
    });
    ACTIVE.scope(RefCell::new(recorder), async {
        record("run_start",json!({"schema_version":1,"conversation_id":id,"attempt":attempt,"rules_version":super::RULES_VERSION}));
        future.await;
        let counts=ACTIVE.with(|a|a.borrow_mut().as_mut().map(|r|std::mem::take(&mut r.details)));
        if let Some(counts)=counts {record("google_usage_by_proposal",json!({"detail_requests":counts}));}
        record("run_end",json!({}));
    }).await;
}

pub(super) fn edition(e: &Edition) -> Value {
    json!({"book_id":e.book_id,"title":e.title,"authors":e.authors,"language":e.language,"external_sources":e.external_sources})
}
pub(super) fn books(books: &[Recommendation]) -> Value {
    json!(books.iter().map(|b|json!({"work_id":b.work_id,"source":b.source,"teacher_recommended":b.teacher_recommended,"editions":b.editions.iter().map(edition).collect::<Vec<_>>()})).collect::<Vec<_>>())
}

pub(super) async fn persisted(pool: &sqlx::PgPool, id: Uuid, attempt: i64) {
    if !enabled() {
        return;
    }
    // Read only this attempt: a concurrent retry must not be attributed to this run.
    type StoredResult = (
        String,
        Option<String>,
        Option<sqlx::types::Json<store::Snapshot>>,
    );
    let row: Result<Option<StoredResult>, _> = sqlx::query_as(
        "SELECT status,error_code,snapshot FROM book_recommendations WHERE conversation_id=$1 AND attempt=$2"
    ).bind(id).bind(attempt).fetch_optional(pool).await;
    match row {
        Ok(Some((status, error, snapshot))) => record(
            "result",
            json!({"status":status,"error_code":error,"books":snapshot.map(|s|books(&s.0.recommendations))}),
        ),
        Ok(None) => record("result", json!({"status":"missing_or_superseded"})),
        Err(_) => record(
            "result",
            json!({"status":"unavailable","error_code":"database_error"}),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn provider_usage_is_recorded_without_request_or_response_content() {
        use crate::ai::genai_provider::{AdapterKind, AiTarget, GenaiClient};
        use crate::ai::{AiProvider, StructuredRequest};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = axum::Router::new().fallback(|| async {
            axum::Json(json!({"id":"synthetic", "object":"chat.completion", "created":0,
                "model":"gpt-test", "choices":[{"index":0,"message":{"role":"assistant","content":"PRIVATE_RESPONSE"},"finish_reason":"stop"}],
                "usage":{"prompt_tokens":17,"completion_tokens":23,"total_tokens":40,
                    "prompt_tokens_details":{"cached_tokens":3},
                    "completion_tokens_details":{"reasoning_tokens":9}}}))
        });
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let dir = std::env::temp_dir().join(format!("recommendation-usage-{}", Uuid::new_v4()));
        let provider = GenaiClient::new().unwrap().provider(AiTarget::new(
            AdapterKind::OpenAI,
            format!("http://{addr}/"),
            "gpt-test",
            "PRIVATE_KEY",
        ));
        scope(Some(&dir), Uuid::new_v4(), 1, async {
            provider
                .complete_json(StructuredRequest {
                    system: "PRIVATE_SYSTEM".into(),
                    input: json!({"context":"PRIVATE_CONTEXT"}),
                    schema: json!({"type":"object","properties":{}}),
                    name: "synthetic".into(),
                })
                .await
                .unwrap();
        })
        .await;
        server.abort();
        let path = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        let content = fs::read_to_string(path).unwrap();
        assert!(!content.contains("PRIVATE_"));
        let usage: Value = content
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|event| event["event"] == "ai_usage")
            .unwrap();
        assert_eq!(usage["data"]["input_tokens"], 17);
        assert_eq!(usage["data"]["output_tokens"], 23);
        assert_eq!(usage["data"]["cached_input_tokens"], 3);
        assert_eq!(usage["data"]["reasoning_tokens"], 9);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn uuids_are_kept_while_other_strings_are_masked() {
        // 首段是 0 加台灣區碼加 6 位數字，單獨套用電話規則會被整段遮蔽。
        let id = Uuid::parse_str("02345678-0000-4000-8000-000000000000").unwrap();
        assert_ne!(crate::ai::pii::mask(id.to_string()), id.to_string());
        let mut value = json!({"owner": id, "contact": "0912345678"});
        sanitize(&mut value);
        assert_eq!(value["owner"], json!(id));
        assert_eq!(value["contact"], "[PHONE]");
    }

    #[tokio::test]
    async fn disabled_scope_has_no_recorder() {
        scope(None, Uuid::new_v4(), 1, async {
            assert!(!enabled());
            record("synthetic", json!({"title":"test"}));
        })
        .await;
        assert!(!enabled());
    }

    #[tokio::test]
    async fn concurrent_scopes_are_private_and_cancelled_runs_remain_partial() {
        let dir = std::env::temp_dir().join(format!("recommendation-trace-{}", Uuid::new_v4()));
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let (recorded_tx, recorded_rx) = tokio::sync::oneshot::channel();
        // 以事件而非時間取消：第二個 scope 寫完 marker 就通知，收到後丟棄（取消）它，
        // 所以不依賴任何逾時長短。
        let cancelled = scope(Some(&dir), second, 1, async {
            record("marker", json!({"owner":second}));
            let _ = recorded_tx.send(());
            std::future::pending::<()>().await;
        });
        tokio::join!(
            scope(Some(&dir), first, 1, async {
                tokio::task::yield_now().await;
                record("marker", json!({"owner":first}));
            }),
            async {
                tokio::select! {
                    () = cancelled => unreachable!("pending future never completes"),
                    _ = recorded_rx => {}
                }
            }
        );
        let files: Vec<_> = fs::read_dir(&dir).unwrap().map(Result::unwrap).collect();
        assert_eq!(files.len(), 2);
        for entry in files {
            let content = fs::read_to_string(entry.path()).unwrap();
            let is_first = entry
                .file_name()
                .to_string_lossy()
                .starts_with(&first.to_string());
            let (owner, other) = if is_first {
                (first, second)
            } else {
                (second, first)
            };
            assert!(content.contains(&owner.to_string()));
            assert!(!content.contains(&other.to_string()));
            assert_eq!(content.contains("run_end"), is_first);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    entry.metadata().unwrap().permissions().mode() & 0o777,
                    0o600
                );
                assert_eq!(
                    fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
                    0o700
                );
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
