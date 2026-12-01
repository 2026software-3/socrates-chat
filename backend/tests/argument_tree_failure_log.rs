//! 論證樹產生失敗時的日誌：記供應商的 HTTP 狀態碼與驗證沒過的規則名稱，不記任何對話或模型輸出的內容。
//! 這個檔案只能有一個測試：tracing 的全域訂閱者整個程序只能設定一次（做法同 `observability_logs.rs`）。

mod common;

use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::http::StatusCode;
use common::{Script::*, *};
use serde_json::Value;
use socrates_chat_backend::logging;
use sqlx::PgPool;
use tracing_subscriber::fmt::MakeWriter;

/// 結構正確，但引文不在對應輪次。引文與標題是刻意放的標記，不得出現在日誌。
const BAD_QUOTE: &str = r#"{"topic_id":"TREE","title":"MARKER-TITLE","nodes":[{"id":"TREE-C0","kind":"claim","label":"支持工具","source_round":1,"evidence":"MARKER-QUOTE","parent":null,"relation":null,"origin":"user"}]}"#;
const NOT_JSON_SCHEMA: &str = r#"{"private":"MARKER-OUTPUT"}"#;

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
    /// 目前為止「論證樹產生失敗」的日誌，依時間順序。
    fn failures(&self) -> Vec<Value> {
        let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
        text.lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|v| v["fields"]["message"] == "argument tree generation failed")
            .collect()
    }
}

async fn status_of(
    app: &axum::Router,
    cookie: &str,
    path: &str,
    method: &str,
) -> (StatusCode, Value) {
    let response = send(app, json_req(method, path, Some(cookie), None)).await;
    let status = response.status();
    (status, json_body(response).await)
}

#[sqlx::test]
async fn failure_logs_carry_the_http_status_and_the_rejecting_rule_but_no_content(pool: PgPool) {
    let logs = Captured::default();
    logging::json_subscriber()
        .with_writer(logs.clone())
        .with_env_filter(logging::env_filter(Some("info")))
        .init();

    let ai = FakeAi::with(vec![
        FailStatus(503),
        Reply(vec![NOT_JSON_SCHEMA]),
        Reply(vec![BAD_QUOTE]),
        Hang,
    ]);
    let mut config = test_config();
    config.argument_tree_timeout = Duration::from_millis(35);
    let app = test_app_with_config(pool.clone(), ai, config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "我支持工具。").await;
    seed_student_message(&pool, &conv, "可以省時。").await;
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();

    let path = format!("/api/conversations/{conv}/argument-tree");
    for _ in 0..4 {
        assert_eq!(
            status_of(&app, &a.student, &path, "POST").await.0,
            StatusCode::ACCEPTED
        );
        // 等背景工作結束（事件，不是睡眠）；失敗後狀態是 failed，才能再次重試
        wait_until_background_idle().await;
        assert_eq!(
            status_of(&app, &a.student, &path, "GET").await.1["status"],
            "failed"
        );
    }

    let failures = logs.failures();
    let fields: Vec<&Value> = failures.iter().map(|v| &v["fields"]).collect();
    assert_eq!(fields.len(), 4, "{fields:?}");

    // 1. 供應商回 503：記狀態碼，沒有規則
    assert_eq!(fields[0]["code"], "argument_tree_ai_failed");
    assert_eq!(fields[0]["http_status"], 503);
    assert!(fields[0].get("rule").is_none(), "{:?}", fields[0]);

    // 2. 輸出不是預期的 JSON 結構：記 output_json，沒有狀態碼
    assert_eq!(fields[1]["code"], "argument_tree_validation_failed");
    assert_eq!(fields[1]["rule"], "output_json");
    assert!(fields[1].get("http_status").is_none(), "{:?}", fields[1]);

    // 3. 結構正確但引文不在對應輪次
    assert_eq!(fields[2]["code"], "argument_tree_validation_failed");
    assert_eq!(fields[2]["rule"], "quote_not_in_round");

    // 4. 逾時：沒有 HTTP 回應，所以兩個欄位都沒有
    assert_eq!(fields[3]["class"], "timeout");
    assert!(fields[3].get("http_status").is_none(), "{:?}", fields[3]);
    assert!(fields[3].get("rule").is_none(), "{:?}", fields[3]);

    // 日誌不含對話原文或模型輸出
    let all = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    for (idx, secret) in [
        "MARKER-QUOTE",
        "MARKER-TITLE",
        "MARKER-OUTPUT",
        "我支持工具",
        "可以省時",
    ]
    .iter()
    .enumerate()
    {
        assert!(!all.contains(secret), "日誌不得含敏感內容（index={idx}）");
    }
}
