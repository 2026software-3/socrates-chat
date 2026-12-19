//! 這個檔案只能有一個測試：tracing 的全域訂閱者整個程序只能設定一次。

use crate::common;

use std::{
    io,
    sync::{Arc, Mutex},
};

use axum::{Router, body::Body, http::Response, http::StatusCode};
use common::*;
use serde_json::json;
use sqlx::PgPool;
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

const STUDENT_NUMBER: &str = "31415926C";
const SEEDED_NUMBER: &str = "10000000A";

async fn login(app: &Router, account: &str, password: &str) -> Response<Body> {
    send(
        app,
        json_req(
            "POST",
            "/api/auth/login",
            None,
            Some(json!({"account": account, "password": password})),
        ),
    )
    .await
}

#[sqlx::test]
async fn logs_never_contain_student_numbers(pool: PgPool) {
    let logs = Captured::default();
    socrates_chat_backend::observability::logging::json_subscriber()
        .with_writer(logs.clone())
        .with_max_level(tracing::Level::TRACE)
        .init();

    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let lower = STUDENT_NUMBER.to_lowercase();

    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/classrooms/{}/roster/import", a.classroom),
            Some(&a.teacher),
            Some(json!({"text": format!("日誌學生,{lower}")})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let temp = json_body(res).await["credentials"][0]["temporary_password"]
        .as_str()
        .unwrap()
        .to_string();

    let wrong_password = format!("Wrong-{}", uuid::Uuid::new_v4());
    let res = login(&app, STUDENT_NUMBER, &wrong_password).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let res = login(&app, &lower, &temp).await;
    assert_eq!(res.status(), StatusCode::OK);
    let cookie = session_cookie(&res).unwrap();
    let me = json_body(send(&app, get("/api/me", Some(&cookie))).await).await;
    assert_eq!(me["student_number"], STUDENT_NUMBER);

    for cookie in [&a.teacher, &a.admin] {
        for path in [
            format!("/api/classrooms/{}/roster", a.classroom),
            format!("/api/classrooms/{}/students", a.classroom),
            "/api/summaries".to_string(),
        ] {
            let res = send(&app, get(&path, Some(cookie))).await;
            assert_eq!(res.status(), StatusCode::OK, "{path}");
        }
    }

    // F-30.5：成功與失敗的更正請求，日誌都不能記下新舊學號。
    let correction_path = format!(
        "/api/students/{}/student-number",
        me["id"].as_str().unwrap()
    );
    for (number, expected) in [
        ("12345679b", StatusCode::NO_CONTENT),
        (SEEDED_NUMBER, StatusCode::CONFLICT),
        ("invalid-number", StatusCode::BAD_REQUEST),
    ] {
        let res = send(
            &app,
            json_req(
                "PUT",
                &correction_path,
                Some(&a.teacher),
                Some(json!({"student_number": number})),
            ),
        )
        .await;
        assert_eq!(res.status(), expected);
    }

    let output = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(
        output.contains("request completed") && output.contains("/api/auth/login"),
        "擷取到請求日誌，下面的斷言才有意義"
    );
    let seeded_lower = SEEDED_NUMBER.to_lowercase();
    for (name, secret) in [
        ("學號（大寫）", STUDENT_NUMBER),
        ("學號（小寫）", lower.as_str()),
        ("預設學生學號（大寫）", SEEDED_NUMBER),
        ("預設學生學號（小寫）", seeded_lower.as_str()),
        ("更正後學號（大寫）", "12345679B"),
        ("更正後學號（小寫）", "12345679b"),
        ("格式錯誤學號", "invalid-number"),
    ] {
        assert!(!output.contains(secret), "日誌不應包含：{name}");
    }
}
