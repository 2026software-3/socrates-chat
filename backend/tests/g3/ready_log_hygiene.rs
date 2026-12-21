//! 這個檔案只能有一個測試：tracing 的全域訂閱者整個程序只能設定一次。

use crate::common;

use std::{
    io,
    sync::{Arc, Mutex},
};

use axum::http::StatusCode;
use common::*;
use sqlx::{PgPool, postgres::PgPoolOptions};
use tracing_subscriber::fmt::MakeWriter;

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

#[sqlx::test]
async fn failed_readiness_check_logs_the_failure_without_connection_details(pool: PgPool) {
    let logs = Captured::default();
    socrates_chat_backend::observability::logging::json_subscriber()
        .with_writer(logs.clone())
        .with_max_level(tracing::Level::TRACE)
        .init();

    let unreachable = PgPoolOptions::new()
        .connect_lazy("postgres://leaky_user:leaky_pass@127.0.0.1:1/leaky_db")
        .unwrap();
    let rejected = PgPoolOptions::new().connect_lazy_with(
        (*pool.connect_options())
            .clone()
            .username("leaky_user")
            .password("leaky_pass")
            .database("leaky_db"),
    );

    for pool in [unreachable, rejected] {
        let res = send(&test_app(pool), get("/ready", None)).await;
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    let output = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert_eq!(
        output.matches("readiness check failed").count(),
        2,
        "failures were not logged: {output}"
    );
    assert!(output.contains("timeout"), "{output}");
    assert!(output.contains("28P01"), "{output}");
    let lower = output.to_lowercase();
    for leaked in [
        "leaky_user",
        "leaky_pass",
        "leaky_db",
        "127.0.0.1",
        "postgres://",
        "refused",
        "os error",
        "error communicating",
        "error returned from database",
        "password authentication",
    ] {
        assert!(!lower.contains(leaked), "log leaks `{leaked}`: {output}");
    }
}
