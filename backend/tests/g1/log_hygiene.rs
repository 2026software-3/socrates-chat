//! 這個檔案只能有一個測試：tracing 的全域訂閱者整個程序只能設定一次。

use crate::common;

use std::{
    io,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    http::{StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use common::*;
use serde_json::json;
use socrates_chat_backend::{
    AppState,
    ai::OpenAiProvider,
    ai::key_pool::KeyPool,
    app,
    classrooms::ai_store::{self, ModelRef},
    teacher_keys::crypto::KeyCipher,
};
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

const STUDENT_MESSAGE: &str = "SECRETMESSAGE老師我覺得存在主義很難懂";
const WRONG_PASSWORD: &str = "SECRETPASSWORD-wrong-1";
const PROVIDER_BODY: &str = "SECRETPROVIDERBODY";
const TEACHER_KEY: &str = "sk-synthetic-LOGS-1111-2222-3333-kkkk";
const REPLACED_TEACHER_KEY: &str = "sk-synthetic-LOGS-9999-8888-7777-rrrr";
const KEY_ENCRYPTION_SECRET: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

async fn rejecting_teacher_provider() -> String {
    let router = Router::new().fallback(|headers: axum::http::HeaderMap| async move {
        let echoed = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": {"message": format!("{PROVIDER_BODY} {echoed}")}})),
        )
            .into_response()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{addr}/v1/")
}
const PURCHASE_DB_DETAIL: &str = "synthetic_part_private_detail";

async fn failing_ai_base_url() -> String {
    let router = Router::new().route(
        "/chat/completions",
        post(|| async {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": PROVIDER_BODY})),
            )
                .into_response()
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{addr}")
}

#[sqlx::test]
async fn logs_never_contain_passwords_emails_keys_or_message_text(pool: PgPool) {
    let logs = Captured::default();
    socrates_chat_backend::observability::logging::json_subscriber()
        .with_writer(logs.clone())
        // 正式程序的 filter，並以最詳細的 `RUST_LOG=trace` 檢驗：genai 會在 trace 層級印出回應本文，
        // 一定要被擋掉（教師 key 的呼叫走 genai，F-40.2）
        .with_env_filter(socrates_chat_backend::observability::logging::env_filter(
            Some("trace"),
        ))
        .init();

    let provider = OpenAiProvider::new(
        &failing_ai_base_url().await,
        Arc::new(KeyPool::new(vec!["SECRETAPIKEY".into()]).unwrap()),
        "some-model",
    );
    register_fixture_pool(&pool);
    let notification_pool = pool.clone();
    let mut config = test_config();
    config.teacher_key_cipher = Some(Arc::new(
        KeyCipher::parse(&format!("k1:{KEY_ENCRYPTION_SECRET}")).unwrap(),
    ));
    config.classroom_ai_routing = true;
    let app = app(
        AppState::new(pool, config, Arc::new(FakeIdentity), Arc::new(provider))
            .with_route_endpoint(rejecting_teacher_provider().await),
    );

    let a = seed_actors(&app).await;
    sqlx::query("UPDATE classrooms SET ai_transitional = true")
        .execute(&notification_pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price) VALUES ('synthetic_part', 'hat', 101, $1, 'Test part', 'Pieza de prueba', 30)")
        .bind(PURCHASE_DB_DETAIL).execute(&notification_pool).await.unwrap();
    sqlx::query("ALTER TABLE store_parts ADD CHECK (price <> 42)")
        .execute(&notification_pool)
        .await
        .unwrap();
    let rejected_price = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/parts/synthetic_part",
            Some(&a.admin),
            Some(json!({"price": 42, "enabled": true})),
        ),
    )
    .await;
    assert_json_error(
        rejected_price,
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
    )
    .await;

    let roster_response = send(
        &app,
        json_req(
            "POST",
            &format!("/api/classrooms/{}/roster/import", a.classroom),
            Some(&a.teacher),
            Some(json!({"text": "隱私測試姓名,98765432a\n隱私錯誤姓名,98765433b,invalid"})),
        ),
    )
    .await;
    assert_eq!(roster_response.status(), StatusCode::OK);
    let roster_result = json_body(roster_response).await;
    assert!(!roster_result.to_string().contains("隱私錯誤姓名"));
    assert!(!roster_result.to_string().contains("98765433"));
    let roster = json_body(
        send(
            &app,
            get(
                &format!("/api/classrooms/{}/students", a.classroom),
                Some(&a.teacher),
            ),
        )
        .await,
    )
    .await;
    let student = roster["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["student_number"] == "98765432A")
        .unwrap();
    let id = student["id"].as_str().unwrap();
    let rejected = send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/students/{id}"),
            Some(&a.teacher),
            Some(json!({"confirm_student_number":"98765432B"})),
        ),
    )
    .await;
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    assert!(!json_body(rejected).await.to_string().contains("98765432"));
    let login_res = send(
        &app,
        json_req(
            "POST",
            "/api/auth/login",
            None,
            Some(json!({"email": "student@example.com", "password": WRONG_PASSWORD})),
        ),
    )
    .await;
    assert_eq!(login_res.status(), StatusCode::UNAUTHORIZED);
    let login_request_id = login_res.headers()[header::HeaderName::from_static("x-request-id")]
        .to_str()
        .unwrap()
        .to_string();
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/users/reset-password",
            Some(&a.admin),
            Some(json!({"email": "reset@example.com"})),
        ),
    )
    .await;
    let temporary_password = json_body(res).await["temporary_password"]
        .as_str()
        .unwrap()
        .to_string();
    let conv = start_conversation(&app, &a).await;
    student_says(&app, &a, &conv, STUDENT_MESSAGE).await;

    let student = json_body(send(&app, get("/api/me", Some(&a.student))).await).await;
    let student_id: Uuid = student["id"].as_str().unwrap().parse().unwrap();
    let mut tx = notification_pool.begin().await.unwrap();
    socrates_chat_backend::student_notifications::record_student_number_correction(
        &mut tx, student_id,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let notices = json_body(send(&app, get("/api/notifications", Some(&a.student))).await).await;
    let notice_id = notices[0]["id"].as_str().unwrap();
    let read_path = format!("/api/notifications/{notice_id}/read");
    let read = send(&app, json_req("POST", &read_path, Some(&a.student), None)).await;
    assert_eq!(read.status(), StatusCode::NO_CONTENT);

    let added = json_body(
        send(
            &app,
            json_req(
                "POST",
                "/api/teacher/keys",
                Some(&a.teacher),
                Some(json!({"provider": "openai", "key": TEACHER_KEY})),
            ),
        )
        .await,
    )
    .await;
    let key_id = added["id"].as_str().unwrap().to_owned();
    let duplicate = send(
        &app,
        json_req(
            "POST",
            "/api/teacher/keys",
            Some(&a.teacher),
            Some(json!({"provider": "openai", "key": TEACHER_KEY})),
        ),
    )
    .await;
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);
    let classroom: Uuid = a.classroom.parse().unwrap();
    ai_store::set(
        &notification_pool,
        classroom,
        ModelRef {
            provider: "openai".into(),
            model: "synthetic-model".into(),
        },
        vec![],
    )
    .await
    .unwrap();
    ai_store::clear_transitional(&notification_pool, classroom)
        .await
        .unwrap();
    let routed = start_conversation(&app, &a).await;
    let (_, events) = student_says_events(&app, &a, &routed, STUDENT_MESSAGE).await;
    let events = events.expect("SSE stream");
    let routed_error = events
        .iter()
        .find(|(name, _)| name == "error")
        .map(|(_, data)| data["code"].clone());
    assert_eq!(routed_error, Some(json!("classroom_ai_unavailable")));
    let replaced = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/teacher/keys/{key_id}"),
            Some(&a.teacher),
            Some(json!({"key": REPLACED_TEACHER_KEY})),
        ),
    )
    .await;
    assert_eq!(replaced.status(), StatusCode::OK);
    let listed = send(&app, get("/api/admin/teacher-keys", Some(&a.admin))).await;
    assert_eq!(listed.status(), StatusCode::OK);
    let deleted = send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/admin/teacher-keys/{key_id}"),
            Some(&a.admin),
            None,
        ),
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    let output = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(!output.contains(student["student_number"].as_str().unwrap()));
    assert!(!output.contains(notice_id));
    let entries: Vec<serde_json::Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).expect("每行 tracing 輸出都應為 JSON"))
        .collect();
    assert!(!entries.is_empty(), "應擷取到 JSON 日誌");
    assert!(entries.iter().any(|entry| {
        entry["fields"]["message"] == "database error" && entry["fields"]["class"] == "23514"
    }));
    assert!(!output.contains(PURCHASE_DB_DETAIL));
    let request_fields = entries
        .iter()
        .filter_map(|entry| entry.get("fields"))
        .find(|fields| {
            fields.get("message") == Some(&json!("request completed"))
                && fields.get("request_id") == Some(&json!(login_request_id))
        })
        .expect("每個 request 都應以回應的 x-request-id 留下完成紀錄");
    let completions: Vec<_> = entries
        .iter()
        .filter_map(|entry| entry.get("fields"))
        .filter(|fields| fields.get("message") == Some(&json!("request completed")))
        .collect();
    assert!(
        completions
            .iter()
            .all(|f| f.get("error_code") != Some(&json!("")))
    );
    assert!(
        completions
            .iter()
            .any(|f| { f.get("status") == Some(&json!(200)) && f.get("error_code").is_none() })
    );
    assert_eq!(request_fields["method"], "POST");
    assert_eq!(request_fields["route"], "/api/auth/login");
    assert_eq!(request_fields["status"], 401);
    assert_eq!(request_fields["error_code"], "invalid_credentials");
    assert!(request_fields["duration_ms"].is_u64());
    let streamed = completions
        .iter()
        .find(|f| f.get("route") == Some(&json!("/api/conversations/{id}/messages")))
        .expect("串流回應結束後也要留下完成紀錄");
    assert_eq!(streamed["status"], 200);
    assert_eq!(streamed["error_code"], "ai_unavailable");
    let provider_entry = entries
        .iter()
        .find(|entry| entry["fields"]["message"] == "AI provider returned an error status")
        .expect("應擷取到 AI provider 錯誤事件");
    assert_eq!(
        provider_entry["span"]["route"],
        "/api/conversations/{id}/messages"
    );
    assert!(
        provider_entry["span"]["request_id"]
            .as_str()
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()),
        "request 內部事件應繼承可用的 request ID"
    );
    assert!(
        output.contains("AI provider returned an error status"),
        "擷取到會寫日誌的路徑，才能證明下面的斷言有意義：{output}"
    );
    for (name, secret) in [
        ("學生訊息", STUDENT_MESSAGE),
        ("錯誤密碼", WRONG_PASSWORD),
        ("AI 服務回應本文", PROVIDER_BODY),
        ("API key", "SECRETAPIKEY"),
        ("教師 API key", TEACHER_KEY),
        ("教師 API key 片段", "1111-2222-3333"),
        ("更換後的教師 API key", REPLACED_TEACHER_KEY),
        ("金鑰加密用的密鑰", KEY_ENCRYPTION_SECRET),
        ("Google client secret", "test-secret"),
        ("學生電子郵件", "student@example.com"),
        ("教師電子郵件", "teacher@example.com"),
        ("重設對象電子郵件", "reset@example.com"),
        ("管理者電子郵件", "admin@example.com"),
        ("臨時密碼", temporary_password.as_str()),
        ("匯入姓名", "隱私測試姓名"),
        ("匯入學號", "98765432"),
        ("錯誤列姓名", "隱私錯誤姓名"),
        ("錯誤列學號", "98765433"),
    ] {
        assert!(!output.contains(secret), "日誌不應包含：{name}");
    }
}
