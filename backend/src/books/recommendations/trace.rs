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
/// Whole UUIDs are not masked.
#[doc(hidden)]
pub fn sanitize(value: &mut Value) {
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

#[doc(hidden)]
pub fn enabled() -> bool {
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

#[doc(hidden)]
pub fn record(event: &'static str, mut data: Value) {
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

#[doc(hidden)]
pub async fn scope(dir: Option<&Path>, id: Uuid, attempt: i64, future: impl Future<Output = ()>) {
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
