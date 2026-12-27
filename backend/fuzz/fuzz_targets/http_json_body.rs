#![no_main]
//! 輸入格式：第一行是 `ROUTES` 的名稱，其餘是請求 body。

use std::sync::LazyLock;

use axum::{
    body::Body,
    http::{Request, header},
};
use libfuzzer_sys::{Corpus, fuzz_mutator, fuzz_target, fuzzer_mutate};
use serde_json::Value;
use socrates_chat_backend::openapi;
use socrates_chat_fuzz::Env;

static ENV: LazyLock<Env> = LazyLock::new(|| Env::new("http_json_body"));

type Route = (&'static str, &'static str, &'static str, &'static str);

const ROUTES: [Route; 52] = [
    ("classroom-create", "teacher", "POST", "/api/classrooms"),
    (
        "classroom-update",
        "teacher",
        "PATCH",
        "/api/classrooms/{edit_classroom}",
    ),
    (
        "classroom-delete",
        "teacher",
        "DELETE",
        "/api/classrooms/{edit_classroom}",
    ),
    (
        "roster-import",
        "teacher",
        "POST",
        "/api/classrooms/{classroom}/roster/import",
    ),
    (
        "student-number",
        "teacher",
        "PUT",
        "/api/students/{student}/student-number",
    ),
    (
        "student-delete",
        "teacher",
        "DELETE",
        "/api/students/{student}",
    ),
    ("regroup", "teacher", "POST", "/api/dashboard/class/regroup"),
    ("topic-create", "teacher", "POST", "/api/topics"),
    (
        "topic-update",
        "teacher",
        "PATCH",
        "/api/topics/{edit_topic}",
    ),
    ("topic-books", "teacher", "PUT", "/api/topics/{topic}/books"),
    (
        "topic-dimensions",
        "teacher",
        "PATCH",
        "/api/topics/{edit_topic}/dimensions",
    ),
    ("activity-create", "teacher", "POST", "/api/activities"),
    (
        "activity-update",
        "teacher",
        "PATCH",
        "/api/activities/{edit_activity}",
    ),
    (
        "activity-delete",
        "teacher",
        "DELETE",
        "/api/activities/{edit_activity}",
    ),
    (
        "activity-books",
        "teacher",
        "PUT",
        "/api/activities/{edit_activity}/topics/{topic}/books",
    ),
    ("book-create", "teacher", "POST", "/api/books"),
    ("book-update", "teacher", "PUT", "/api/books/{book}"),
    ("book-move", "teacher", "PUT", "/api/books/{edit_book}/work"),
    (
        "book-status",
        "admin",
        "PATCH",
        "/api/books/{edit_book}/status",
    ),
    ("book-delete", "admin", "DELETE", "/api/books/{edit_book}"),
    (
        "work-rename",
        "teacher",
        "PATCH",
        "/api/book-works/{edit_work}",
    ),
    (
        "work-editions",
        "teacher",
        "POST",
        "/api/book-works/{edit_work}/editions",
    ),
    (
        "work-merge",
        "teacher",
        "POST",
        "/api/book-works/{edit_work}/merge",
    ),
    (
        "work-status",
        "admin",
        "PATCH",
        "/api/book-works/{edit_work}/status",
    ),
    (
        "work-delete",
        "admin",
        "DELETE",
        "/api/book-works/{edit_work}",
    ),
    ("key-create", "teacher", "POST", "/api/teacher/keys"),
    ("key-replace", "teacher", "PUT", "/api/teacher/keys/{key}"),
    ("me-update", "student", "PATCH", "/api/me"),
    ("complaint-create", "student", "POST", "/api/complaints"),
    (
        "conversation-create",
        "student",
        "POST",
        "/api/conversations",
    ),
    (
        "message-send",
        "student",
        "POST",
        "/api/conversations/{conversation}/messages",
    ),
    (
        "message-edit",
        "student",
        "POST",
        "/api/conversations/{conversation}/messages/{message}/edit",
    ),
    (
        "part-purchase",
        "student",
        "POST",
        "/api/parts/{part}/purchase",
    ),
    ("outfit-save", "student", "PUT", "/api/outfits/1"),
    (
        "task-claim",
        "student",
        "POST",
        "/api/tasks/daily_dialogue/claim",
    ),
    (
        "achievement-create",
        "admin",
        "POST",
        "/api/admin/achievements",
    ),
    (
        "achievement-update",
        "admin",
        "PATCH",
        "/api/admin/achievements/first_dialogue",
    ),
    ("admin-add", "admin", "POST", "/api/admin/admins"),
    ("teacher-add", "admin", "POST", "/api/admin/teachers"),
    (
        "announcement-create",
        "admin",
        "POST",
        "/api/admin/announcements",
    ),
    (
        "announcement-update",
        "admin",
        "PATCH",
        "/api/admin/announcements/{announcement}",
    ),
    (
        "complaint-update",
        "admin",
        "PATCH",
        "/api/admin/complaints/{complaint}",
    ),
    ("part-update", "admin", "PATCH", "/api/admin/parts/{part}"),
    (
        "service-check",
        "admin",
        "POST",
        "/api/admin/services/check",
    ),
    (
        "system-key-create",
        "admin",
        "POST",
        "/api/admin/system-ai/keys",
    ),
    (
        "system-key-replace",
        "admin",
        "PUT",
        "/api/admin/system-ai/keys/{system_key}",
    ),
    (
        "task-update",
        "admin",
        "PATCH",
        "/api/admin/tasks/daily_dialogue",
    ),
    (
        "password-reset",
        "admin",
        "POST",
        "/api/admin/users/reset-password",
    ),
    (
        "voice-node-create",
        "admin",
        "POST",
        "/api/admin/voice-nodes",
    ),
    (
        "voice-node-update",
        "admin",
        "PATCH",
        "/api/admin/voice-nodes/{voice_node}",
    ),
    (
        "service-node-create",
        "admin",
        "POST",
        "/api/admin/voice-service-nodes",
    ),
    (
        "service-node-update",
        "admin",
        "PATCH",
        "/api/admin/voice-service-nodes/{service_node}",
    ),
];

/// 帶 JSON 本文但不測的端點。
const EXCLUDED: [&str; 9] = [
    // 由 http_auth 負責，或會讓測試用的 session 失效
    "POST /api/auth/login",
    "POST /api/auth/change-password",
    "PUT /api/admin/users/{id}/status",
    // 開啟後其他請求都回 503
    "PUT /api/admin/maintenance",
    // 合法的本文會呼叫外部服務
    "PUT /api/admin/system-ai/model",
    "PUT /api/admin/system-ai/off-topic-model",
    "PUT /api/classrooms/{id}/ai-settings",
    // 沒有設定語音服務時固定回 503
    "POST /api/voice/speech",
    "POST /api/voice/transcribe",
];

/// 新增帶本文的端點時，要加進 `ROUTES` 或 `EXCLUDED`，不能默默漏掉。
fn assert_every_operation_is_listed() {
    let doc = serde_json::to_value(openapi::document()).unwrap();
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, spec) in item.as_object().unwrap() {
            let method = method.to_uppercase();
            let name = format!("{method} {path}");
            let listed = EXCLUDED.contains(&name.as_str())
                || ROUTES
                    .iter()
                    .any(|r| r.2 == method && same_route(r.3, path));
            assert!(
                listed || spec.get("requestBody").is_none(),
                "{name} is neither fuzzed nor excluded"
            );
        }
    }
}

fn same_route(path: &str, template: &str) -> bool {
    path.split('/').count() == template.split('/').count()
        && path
            .split('/')
            .zip(template.split('/'))
            .all(|(a, b)| a == b || b.starts_with('{'))
}

fuzz_target!(
    init: {
        assert_every_operation_is_listed();
        LazyLock::force(&ENV);
    },
    |text: &str| -> Corpus {
        let Some((name, body)) = text.split_once('\n') else {
            return Corpus::Reject;
        };
        let Some((_, role, method, path)) = ROUTES.iter().find(|r| r.0 == name) else {
            return Corpus::Reject;
        };
        send(role, method, path, body);
        if name == "classroom-update" {
            // 封存的教室不能再修改，復原後下一個輸入才測得到
            send(role, method, path, r#"{"is_archived":false}"#);
        }
        Corpus::Keep
    }
);

fn send(role: &str, method: &str, path: &str, body: &str) {
    let req = Request::builder()
        .method(method)
        .uri(ENV.fill(path))
        .header(header::ORIGIN, "https://app.test")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, ENV.cookie(role).unwrap())
        .body(Body::from(ENV.fill(body)))
        .unwrap();
    ENV.send(req);
}

// 逐 byte 變異幾乎都會弄壞 JSON，停在解析階段；所以多半只換掉其中一個值，讓請求走到驗證與資料庫。
fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    mutate(data, size, max_size, seed).unwrap_or_else(|| fuzzer_mutate(data, size, max_size))
});

const VALUES: [&str; 14] = [
    "null",
    "true",
    "false",
    "0",
    "-1",
    "1e400",
    "9223372036854775808",
    "[]",
    "{}",
    r#""""#,
    r#""\u0000""#,
    r#""{topic}""#,
    r#""+262142-12-31T23:59:59Z""#,
    r#""-262143-01-01T00:00:00Z""#,
];

fn mutate(data: &mut [u8], size: usize, max_size: usize, seed: u32) -> Option<usize> {
    let mut pick = seed as usize;
    let mut choose = |n: usize| {
        let chosen = pick % n;
        pick /= n;
        chosen
    };
    let text = std::str::from_utf8(&data[..size]).ok()?;
    let (name, body) = text.split_once('\n')?;
    let mut json: Value = serde_json::from_str(body).ok()?;
    let action = choose(8);
    if action == 0 {
        return None;
    }
    let count = leaves(&mut json).len();
    let leaf = leaves(&mut json).into_iter().nth(choose(count.max(1)))?;
    match leaf {
        Value::String(s) if action > 2 => {
            let len = s.len();
            let mut bytes = std::mem::take(s).into_bytes();
            bytes.resize(len + 64, 0);
            let new = fuzzer_mutate(&mut bytes, len, len + 64);
            *s = String::from_utf8_lossy(&bytes[..new]).into_owned();
        }
        // 1e400 這類 serde_json 不接受的字面值，改以字串送出
        leaf => {
            let raw = VALUES[choose(VALUES.len())];
            *leaf = serde_json::from_str(raw).unwrap_or_else(|_| Value::from(raw));
        }
    }
    let out = format!("{name}\n{json}");
    if out.len() > max_size {
        return None;
    }
    data[..out.len()].copy_from_slice(out.as_bytes());
    Some(out.len())
}

fn leaves(value: &mut Value) -> Vec<&mut Value> {
    let is_leaf = match value {
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => true,
    };
    match value {
        value if is_leaf => vec![value],
        Value::Array(items) => items.iter_mut().flat_map(leaves).collect(),
        Value::Object(map) => map.values_mut().flat_map(leaves).collect(),
        _ => Vec::new(),
    }
}
