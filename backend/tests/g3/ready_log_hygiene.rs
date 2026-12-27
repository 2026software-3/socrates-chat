use crate::{common, logs};

use axum::http::StatusCode;
use common::*;
use sqlx::{PgPool, postgres::PgPoolOptions};

#[sqlx::test]
async fn failed_readiness_check_logs_the_failure_without_connection_details(pool: PgPool) {
    let (logs, _guard) = logs::capture(|writer| {
        socrates_chat_backend::observability::logging::json_subscriber()
            .with_writer(writer)
            .with_max_level(tracing::Level::TRACE)
    });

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

    let output = logs.text();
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
