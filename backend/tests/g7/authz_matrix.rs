//! 由 OpenAPI 文件產生的授權測試：每個端點都會被測到，新增端點時不必記得補測試。
//! 個別功能的授權細節仍由各功能的測試負責，這裡只驗整個 API 都要成立的規則。

use std::{collections::BTreeSet, fmt::Write as _, path::Path, sync::Arc};

use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState,
    ai::providers::{KeyCheck, KeyVerifier, Provider},
    app, openapi,
    student_notifications::record_student_number_correction,
    teacher_keys::crypto::KeyCipher,
};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

/// 不必登入的端點。新增一項等於對外公開一個端點，要在 PR 說明理由。
const PUBLIC: [&str; 7] = [
    "GET /api/announcements",
    "GET /api/auth/google/callback",
    "GET /api/auth/google/login",
    "GET /api/demo/accounts",
    "GET /ready",
    "POST /api/auth/login",
    "POST /api/auth/logout",
];

/// 路徑帶 id，但不屬於某位教師或學生的資源（題庫、書庫、商店、任務為全域，S-14）。
/// 造型路徑的編號是自己的第幾套，指不到別人的造型。
/// 管理端點由角色矩陣保證只有管理者能用。
const SHARED_PREFIXES: [&str; 7] = [
    "/api/admin/",
    "/api/book-works/",
    "/api/books/",
    "/api/outfits/",
    "/api/parts/",
    "/api/tasks/",
    "/api/topics/",
];

/// 不會回一般 JSON 的 GET：WebSocket、SSE 與導向 Google。
const NOT_CRAWLED: [&str; 4] = [
    "/api/auth/google/callback",
    "/api/auth/google/link",
    "/api/conversations/{id}/stream",
    "/api/conversations/{id}/voice",
];

const ENDED: &str = "已結束對話的合成原文甲";
const ACTIVE: &str = "進行中對話的合成原文乙";
const PRACTICE: &str = "個人練習的合成原文丙";

struct Op {
    method: String,
    path: String,
    spec: Value,
}

impl Op {
    fn name(&self) -> String {
        format!("{} {}", self.method, self.path)
    }

    fn has_id(&self) -> bool {
        self.path.contains('{')
    }

    fn is_public(&self) -> bool {
        self.spec["security"] == json!([{}])
    }

    fn documents(&self, status: StatusCode) -> bool {
        self.spec["responses"].get(status.as_str()).is_some()
    }

    fn request(&self, path: &str, cookie: Option<&str>, body: Option<Value>) -> Request<Body> {
        json_req(&self.method, path, cookie, body)
    }
}

fn operations() -> Vec<Op> {
    let doc = serde_json::to_value(openapi::document()).unwrap();
    let mut ops = Vec::new();
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, spec) in item.as_object().unwrap() {
            ops.push(Op {
                method: method.to_uppercase(),
                path: path.clone(),
                spec: spec.clone(),
            });
        }
    }
    assert!(ops.len() >= 150, "only {} operations found", ops.len());
    ops
}

fn fill(path: &str, mut value: impl FnMut(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some((before, after)) = rest.split_once('{') {
        let (name, tail) = after.split_once('}').unwrap();
        out.push_str(before);
        out.push_str(&value(name));
        rest = tail;
    }
    out + rest
}

fn with_random_ids(path: &str) -> String {
    fill(path, |_| Uuid::new_v4().to_string())
}

/// 由 schema 產生的最小合法本文。本文不合法時 400 會蓋過角色檢查，矩陣就會記錯。
fn minimal_body(doc: &Value, op: &Op) -> Option<Value> {
    let schema = &op.spec["requestBody"]["content"]["application/json"]["schema"];
    schema.is_object().then(|| minimal(doc, schema))
}

fn minimal(doc: &Value, schema: &Value) -> Value {
    if let Some(reference) = schema["$ref"].as_str() {
        return minimal(doc, doc.pointer(&reference[1..]).unwrap());
    }
    if let Some(options) = schema["oneOf"].as_array() {
        return minimal(doc, &options[0]);
    }
    if let Some(first) = schema["enum"].get(0) {
        return first.clone();
    }
    match (schema["type"].as_str(), schema["format"].as_str()) {
        (Some("object"), _) => schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|name| {
                let name = name.as_str().unwrap();
                (name.to_owned(), minimal(doc, &schema["properties"][name]))
            })
            .collect::<serde_json::Map<_, _>>()
            .into(),
        (Some("array"), _) => json!([]),
        (Some("boolean"), _) => json!(false),
        (Some("integer" | "number"), _) => json!(1),
        (_, Some("uuid")) => json!(Uuid::new_v4()),
        (_, Some("date")) => json!("2026-01-01"),
        (_, Some("date-time")) => json!("2026-01-01T00:00:00Z"),
        (Some("string"), _) => json!("x"),
        // 可為 null 的必填欄位
        _ => Value::Null,
    }
}

async fn status_and_text(app: &Router, req: Request<Body>) -> (StatusCode, String) {
    let res = send(app, req).await;
    let status = res.status();
    (status, text_body(res).await)
}

fn error_code(text: &str) -> String {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v["error"]["code"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

struct AnyKeyWorks;

#[async_trait]
impl KeyVerifier for AnyKeyWorks {
    async fn verify_key(&self, _provider: &Provider, _key: &str) -> KeyCheck {
        KeyCheck::Usable
    }
}

fn matrix_app(pool: PgPool) -> Router {
    register_fixture_pool(&pool);
    let mut config = test_config();
    config.api_limits = unlimited_api();
    // 沒有語音節點時一律先回 503，測不到對話是不是自己的
    config.cascade_realtime_url = Some("ws://127.0.0.1:1/v1/realtime".to_owned());
    config.cascade_llm_token = Some("synthetic-token".to_owned());
    config.teacher_key_cipher = Some(Arc::new(
        KeyCipher::parse("k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=").unwrap(),
    ));
    let state = AppState::new(pool, config, Arc::new(FakeIdentity), FakeAi::with(vec![]))
        .with_key_verifier(Arc::new(AnyKeyWorks));
    app(state)
}

fn assert_none(what: &str, problems: &[String]) {
    assert!(
        problems.is_empty(),
        "{what}（{} 項）：\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[sqlx::test]
async fn every_operation_requires_login_unless_listed_as_public(pool: PgPool) {
    let app = matrix_app(pool);
    let ops = operations();
    let public: BTreeSet<_> = ops.iter().filter(|o| o.is_public()).map(Op::name).collect();
    assert_eq!(public, PUBLIC.map(str::to_owned).into());

    let mut problems = Vec::new();
    for op in ops.iter().filter(|o| !o.is_public()) {
        for cookie in [None, Some("sid=not-a-session")] {
            let req = op.request(&with_random_ids(&op.path), cookie, None);
            let (status, text) = status_and_text(&app, req).await;
            if status != StatusCode::UNAUTHORIZED {
                problems.push(format!(
                    "{} with {cookie:?} -> {status} {}",
                    op.name(),
                    error_code(&text)
                ));
            }
        }
    }
    assert_none("未登入應回 401", &problems);
}

#[sqlx::test]
async fn every_write_rejects_a_missing_or_foreign_origin(pool: PgPool) {
    let app = matrix_app(pool);
    let a = seed_actors(&app).await;
    let mut problems = Vec::new();
    for op in operations().iter().filter(|o| o.method != "GET") {
        for origin in [None, Some("https://evil.test"), Some("null")] {
            let mut req = op.request(&with_random_ids(&op.path), Some(&a.admin), None);
            req.headers_mut().remove(header::ORIGIN);
            if let Some(origin) = origin {
                req.headers_mut()
                    .insert(header::ORIGIN, origin.parse().unwrap());
            }
            let (status, text) = status_and_text(&app, req).await;
            if status != StatusCode::FORBIDDEN || error_code(&text) != "csrf" {
                problems.push(format!("{} from {origin:?} -> {status}", op.name()));
            }
        }
    }
    assert_none("跨來源的寫入應回 403 csrf", &problems);
}

/// 每個端點有哪些身分通得過角色檢查，記在 `authz_matrix.tsv`。
/// 端點或權限有變動時，用 `UPDATE_AUTHZ_MATRIX=1` 更新，並在 PR 逐行確認差異。
#[sqlx::test]
async fn role_access_matches_the_reviewed_matrix(pool: PgPool) {
    let app = matrix_app(pool);
    let a = seed_actors(&app).await;
    let roles = [&a.outsider, &a.student, &a.teacher, &a.admin];
    let mut actual = String::from("operation\toutsider\tstudent\tteacher\tadmin\n");
    let mut undocumented = Vec::new();
    let doc = serde_json::to_value(openapi::document()).unwrap();
    for op in operations().iter().filter(|o| !o.is_public()) {
        actual += &op.name();
        for cookie in roles {
            let body = minimal_body(&doc, op);
            let req = op.request(&with_random_ids(&op.path), Some(cookie), body);
            let (status, text) = status_and_text(&app, req).await;
            let denied = matches!(error_code(&text).as_str(), "forbidden" | "not_enrolled");
            write!(actual, "\t{}", if denied { "-" } else { "yes" }).unwrap();
            if !op.documents(status) {
                undocumented.push(format!("{} -> {status} {}", op.name(), error_code(&text)));
            }
        }
        actual.push('\n');
    }

    for line in actual.lines().filter(|l| l.contains(" /api/admin/")) {
        assert!(line.ends_with("\t-\t-\t-\tyes"), "只有管理者能用：{line}");
    }
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/g7/authz_matrix.tsv");
    if std::env::var_os("UPDATE_AUTHZ_MATRIX").is_some() {
        std::fs::write(&file, &actual).unwrap();
    }
    let reviewed = std::fs::read_to_string(&file).unwrap_or_default();
    let changed: Vec<_> = actual
        .lines()
        .filter(|l| !reviewed.lines().any(|r| r == *l))
        .map(|l| format!("+ {l}"))
        .chain(
            reviewed
                .lines()
                .filter(|r| !actual.lines().any(|l| l == *r))
                .map(|r| format!("- {r}")),
        )
        .collect();
    assert_none("角色權限與 authz_matrix.tsv 不同", &changed);
    assert_none("OpenAPI 沒有記載的狀態碼", &undocumented);
}

/// 一位教師與一位學生（A 班）的全部資源，以及 B 班的教師與學生。
struct Scene {
    a: Actors,
    teacher_b: String,
    student_b: String,
    room: String,
    activity: String,
    topic: String,
    student: String,
    key: String,
    notification: String,
    ended: String,
    active: String,
    practice: String,
    message: String,
    job: String,
}

async fn created(app: &Router, cookie: &str, path: &str, body: Value) -> String {
    let (status, text) =
        status_and_text(app, json_req("POST", path, Some(cookie), Some(body))).await;
    assert!(status.is_success(), "POST {path} -> {status} {text}");
    let body: Value = serde_json::from_str(&text).unwrap();
    body["id"].as_str().unwrap().to_owned()
}

async fn scene(app: &Router, pool: &PgPool) -> Scene {
    let a = seed_actors(app).await;
    let teachers = json!({"email": "teacher-b@example.com"});
    let req = json_req(
        "POST",
        "/api/admin/teachers",
        Some(&a.admin),
        Some(teachers),
    );
    assert!(send(app, req).await.status().is_success());
    let teacher_b = login_as(app, "sub-teacher-b", "teacher-b@example.com").await;
    let room_b = create_classroom(app, &teacher_b, "B 班").await;
    let res = import_roster_linking_emails(app, &teacher_b, &room_b, "bee@example.com").await;
    assert!(res.status().is_success());
    let student_b = login_as(app, "sub-bee", "bee@example.com").await;

    let topic = create_topic(app, &a, "電車難題").await;
    let second_topic = create_topic(app, &a, "忒修斯之船").await;
    let activity = publish_activity(app, &a, "A 班活動", &topic).await;
    let other = publish_activity(app, &a, "A 班另一個活動", &second_topic).await;
    let conversations = "/api/conversations";
    let ended = start_from_activity(app, &a.student, &activity).await;
    let active = start_from_activity(app, &a.student, &other).await;
    let practice = created(app, &a.student, conversations, json!({"topic_id": topic})).await;
    for (id, text) in [(&ended, ENDED), (&active, ACTIVE), (&practice, PRACTICE)] {
        seed_student_message(pool, id, text).await;
    }
    for id in [&ended, &practice] {
        let id: Uuid = id.parse().unwrap();
        sqlx::query(
            "INSERT INTO summaries (conversation_id, status, stance, reasons, claim, completed_at)
             VALUES ($1, 'ready', '立場', '理由', '主張', now())",
        )
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
    }
    let student: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind("student@example.com")
        .fetch_one(pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    record_student_number_correction(&mut tx, student)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let notification: Uuid =
        sqlx::query_scalar("SELECT id FROM student_notifications WHERE user_id = $1")
            .bind(student)
            .fetch_one(pool)
            .await
            .unwrap();
    let message: Uuid = sqlx::query_scalar("SELECT id FROM messages WHERE content = $1")
        .bind(ENDED)
        .fetch_one(pool)
        .await
        .unwrap();
    let job: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_jobs (kind, owner_user_id, scope_key) VALUES ('argument_tree', $1, 'a')
         RETURNING id",
    )
    .bind(student)
    .fetch_one(pool)
    .await
    .unwrap();
    let key = json!({"provider": "openai", "key": "sk-synthetic-AAAA-1111-2222-3333-aaaa"});
    Scene {
        room: a.classroom.clone(),
        key: created(app, &a.teacher, "/api/teacher/keys", key).await,
        student: student.to_string(),
        notification: notification.to_string(),
        message: message.to_string(),
        job: job.to_string(),
        a,
        teacher_b,
        student_b,
        activity,
        topic,
        ended,
        active,
        practice,
    }
}

impl Scene {
    /// 路徑參數對應的 A 班資源；沒有對照時回 `None`。
    fn id(&self, path: &str, param: &str, conversation: &str) -> Option<String> {
        let value = match (param, path.split('/').nth(2)?) {
            ("topic_id", _) | ("id", "topics") => &self.topic,
            ("message_id", _) => &self.message,
            ("email", "classrooms" | "students") | ("id", "students") => &self.student,
            ("id", "classrooms") => &self.room,
            ("id", "activities" | "catalog") => &self.activity,
            ("id", "conversations" | "summaries") => conversation,
            ("id", "ai-jobs") => &self.job,
            ("id", "notifications") => &self.notification,
            ("id", "teacher") => &self.key,
            _ => return None,
        };
        Some(value.to_owned())
    }

    /// 指向 A 班資源的查詢參數，只帶契約上有的。
    fn query(&self, op: &Op) -> String {
        let mut query = String::new();
        for param in op.spec["parameters"].as_array().into_iter().flatten() {
            let value = match param["name"].as_str().unwrap() {
                "classroom_id" => &self.room,
                "activity" | "activity_id" => &self.activity,
                "topic" | "topic_id" => &self.topic,
                "student" | "user_id" => &self.student,
                _ => continue,
            };
            if param["in"] == "query" {
                let sep = if query.is_empty() { '?' } else { '&' };
                write!(query, "{sep}{}={value}", param["name"].as_str().unwrap()).unwrap();
            }
        }
        query
    }

    /// 合法的本文：不合法時 400 會先發生，就看不出授權有沒有擋。
    fn body(&self, op: &str) -> Option<Value> {
        Some(match op {
            "DELETE /api/activities/{id}" => json!({"confirm_title": "A 班活動"}),
            "PATCH /api/activities/{id}" => json!({"title": "被改掉的活動"}),
            "PUT /api/activities/{id}/topics/{topic_id}/books" => json!({"work_ids": []}),
            "DELETE /api/classrooms/{id}" => json!({"confirm_name": "測試教室"}),
            "PATCH /api/classrooms/{id}" => json!({"name": "被改掉的教室"}),
            "PUT /api/classrooms/{id}/ai-settings" => {
                json!({"provider": "openai", "model": "gpt-test", "data_flow_confirmed": true})
            }
            "POST /api/classrooms/{id}/roster/import" => json!({"text": "外人,10000009Z"}),
            "POST /api/conversations/{id}/messages" => json!({"content": "代替別人發言"}),
            "POST /api/conversations/{id}/messages/{message_id}/edit" => {
                json!({"content": "改寫別人的話", "last_message_id": self.message})
            }
            "DELETE /api/students/{email}" => json!({"confirm_student_number": "10000000A"}),
            "PUT /api/students/{id}/student-number" => json!({"student_number": "10000001B"}),
            "PUT /api/teacher/keys/{id}" => json!({"key": "sk-synthetic-BBBB-1111-2222-3333-bbbb"}),
            _ => return None,
        })
    }

    /// 以某個身分讀取全部 GET 端點，路徑與查詢參數都指向 A 班的資源。
    async fn crawl(&self, app: &Router, cookie: &str) -> Vec<(String, StatusCode, String)> {
        let mut out = Vec::new();
        let mut undocumented = Vec::new();
        for op in operations() {
            if op.method != "GET" || NOT_CRAWLED.contains(&op.path.as_str()) {
                continue;
            }
            let mut urls = BTreeSet::new();
            for conversation in [&self.ended, &self.active, &self.practice] {
                let path = fill(&op.path, |param| {
                    self.id(&op.path, param, conversation)
                        .unwrap_or_else(|| Uuid::new_v4().to_string())
                });
                urls.insert(path.clone() + &self.query(&op));
                if !op.has_id() {
                    urls.insert(path);
                }
            }
            for url in urls {
                let (status, text) = status_and_text(app, get(&url, Some(cookie))).await;
                if !op.documents(status) {
                    undocumented.push(format!("GET {url} -> {status} {}", error_code(&text)));
                }
                // 錯誤回應帶有每次不同的 request_id，只留狀態碼
                let text = if status.is_success() {
                    text
                } else {
                    String::new()
                };
                out.push((format!("GET {url}"), status, text));
            }
        }
        assert_none("OpenAPI 沒有記載的狀態碼", &undocumented);
        out
    }
}

#[sqlx::test]
async fn other_classrooms_cannot_reach_any_private_resource_by_id(pool: PgPool) {
    let app = matrix_app(pool.clone());
    let s = scene(&app, &pool).await;
    let private: Vec<_> = operations()
        .into_iter()
        .filter(|o| o.has_id() && !SHARED_PREFIXES.iter().any(|p| o.path.starts_with(p)))
        .collect();
    let before = [
        s.crawl(&app, &s.a.teacher).await,
        s.crawl(&app, &s.a.student).await,
    ];

    let mut problems = Vec::new();
    for op in &private {
        let name = op.name();
        let body = s.body(&name);
        assert_eq!(
            op.spec.get("requestBody").is_some(),
            body.is_some(),
            "{name}：請在 Scene::body 補上合法的本文"
        );
        let path = fill(&op.path, |param| {
            s.id(&op.path, param, &s.ended).unwrap_or_else(|| {
                panic!("{name}：請在 Scene::id 補上 {param}，全域資源則加進 SHARED_PREFIXES")
            })
        });
        for (who, cookie) in [("teacher B", &s.teacher_b), ("student B", &s.student_b)] {
            let req = op.request(&path, Some(cookie), body.clone());
            let (status, text) = status_and_text(&app, req).await;
            if !matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) {
                problems.push(format!("{who}: {name} -> {status} {}", error_code(&text)));
            }
        }
    }
    assert_none("存取別人的資源應回 403 或 404", &problems);

    // 擁有者讀得到，代表上面用的是真的 id；內容沒變，代表沒有「回 404 但其實改了」
    let after = [
        s.crawl(&app, &s.a.teacher).await,
        s.crawl(&app, &s.a.student).await,
    ];
    for (before, after) in before.iter().zip(&after) {
        let readable = before.iter().filter(|r| r.1 == StatusCode::OK).count();
        assert!(readable >= 20, "擁有者只讀得到 {readable} 個端點");
        for (b, a) in before.iter().zip(after) {
            let is_private = private.iter().any(|o| {
                o.path
                    .split('{')
                    .next()
                    .is_some_and(|prefix| b.0[4..].starts_with(prefix))
            });
            if is_private {
                assert_eq!(b, a, "越權請求改到了資料");
            }
        }
    }
}

#[sqlx::test]
async fn reads_never_leak_content_across_the_privacy_boundary(pool: PgPool) {
    let app = matrix_app(pool.clone());
    let s = scene(&app, &pool).await;
    let ids = [
        &s.room,
        &s.activity,
        &s.student,
        &s.key,
        &s.notification,
        &s.ended,
        &s.active,
        &s.practice,
        &s.message,
        &s.job,
    ];
    let all = [ENDED, ACTIVE, PRACTICE];
    let mut stranger: Vec<&str> = all.to_vec();
    stranger.extend(ids.map(String::as_str));

    let mut problems = Vec::new();
    for (who, cookie, forbidden) in [
        ("teacher B", &s.teacher_b, stranger.clone()),
        ("student B", &s.student_b, stranger.clone()),
        ("outsider", &s.a.outsider, stranger),
        // 教師只能看已結束的活動對話原文（S-02.1）
        ("teacher A", &s.a.teacher, vec![ACTIVE, PRACTICE]),
        // 管理介面一律以 `message` 代替原文（S-02.1）
        ("admin", &s.a.admin, all.to_vec()),
    ] {
        for (request, _, text) in s.crawl(&app, cookie).await {
            for secret in forbidden.iter().filter(|x| text.contains(**x)) {
                problems.push(format!("{who}: {request} 出現 {secret}"));
            }
        }
    }
    assert_none("不該看到的內容", &problems);

    // 這三段原文確實讀得到，上面的「沒出現」才有意義
    let own = s.crawl(&app, &s.a.student).await;
    let teacher = s.crawl(&app, &s.a.teacher).await;
    for text in all {
        assert!(own.iter().any(|r| r.2.contains(text)), "學生讀不到 {text}");
    }
    assert!(teacher.iter().any(|r| r.2.contains(ENDED)));
}

/// id 放在本文而不是路徑時，同樣不能引用別人的資源。
#[sqlx::test]
async fn request_bodies_cannot_reference_private_resources_of_others(pool: PgPool) {
    let app = matrix_app(pool.clone());
    let s = scene(&app, &pool).await;
    let mut problems = Vec::new();
    for (who, cookie, path, body) in [
        (
            "teacher B",
            &s.teacher_b,
            "/api/activities",
            json!({"title": "塞進別人的教室", "topic_ids": [s.topic], "classroom_id": s.room}),
        ),
        (
            "teacher B",
            &s.teacher_b,
            "/api/dashboard/class/regroup",
            json!({"activity_id": s.activity, "topic_id": s.topic}),
        ),
        (
            "student B",
            &s.student_b,
            "/api/conversations",
            json!({"activity_id": s.activity, "topic_id": s.topic}),
        ),
        (
            "student B",
            &s.student_b,
            "/api/complaints",
            json!({"category": "other", "description": "合成", "conversation_id": s.ended}),
        ),
    ] {
        let req = json_req("POST", path, Some(cookie), Some(body));
        let (status, text) = status_and_text(&app, req).await;
        if !status.is_client_error() {
            problems.push(format!("{who}: POST {path} -> {status} {text}"));
        }
    }
    assert_none("不該接受別人的資源", &problems);
}
