use crate::common;

use std::{
    io,
    sync::{Arc, Mutex},
};

use common::*;
use socrates_chat_backend::teacher_keys::usage;
use sqlx::PgPool;
use tracing_subscriber::fmt::MakeWriter;
use uuid::Uuid;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

struct Sink(Arc<Mutex<Vec<u8>>>);

impl io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Sink;
    fn make_writer(&'a self) -> Sink {
        Sink(self.0.clone())
    }
}

impl Captured {
    fn take(&self) -> Vec<serde_json::Value> {
        let text = String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

#[sqlx::test]
async fn deleted_key_is_debug_and_other_failures_stay_warn(pool: PgPool) {
    let teacher = seed_user(&pool, "t@example.com").await;
    let classroom: Uuid = sqlx::query_scalar(
        "INSERT INTO classrooms (name, created_by) VALUES ('c', $1) RETURNING id",
    )
    .bind(teacher)
    .fetch_one(&pool)
    .await
    .unwrap();
    let fk_error = usage::record(&pool, Uuid::new_v4(), classroom, "openai", "m", None)
        .await
        .unwrap_err();

    let logs = Captured::default();
    let _guard = tracing::subscriber::set_default(
        socrates_chat_backend::observability::logging::json_subscriber()
            .with_writer(logs.clone())
            .with_max_level(tracing::Level::DEBUG)
            .finish(),
    );

    usage::log_record_failure(&fk_error);
    let lines = logs.take();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["level"], "DEBUG");
    assert!(
        lines[0]["fields"]["message"]
            .as_str()
            .unwrap()
            .contains("key was deleted"),
        "{lines:?}"
    );
    assert_eq!(lines[0]["fields"]["class"], "23503");

    usage::log_record_failure(&sqlx::Error::PoolTimedOut);
    let lines = logs.take();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["level"], "WARN");
    assert_eq!(lines[0]["fields"]["message"], "failed to record AI usage");
}
