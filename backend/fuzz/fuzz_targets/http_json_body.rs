#![no_main]
//! 輸入格式：第一行是 `ROUTES` 的名稱，其餘是請求 body。

use std::sync::LazyLock;

use axum::{
    body::Body,
    http::{Request, header},
};
use libfuzzer_sys::{Corpus, fuzz_mutator, fuzz_target, fuzzer_mutate};
use serde_json::Value;
use socrates_chat_fuzz::Env;

static ENV: LazyLock<Env> = LazyLock::new(|| Env::new("http_json_body"));

const ROUTES: [(&str, &str, &str, &str); 10] = [
    ("classroom-create", "teacher", "POST", "/api/classrooms"),
    (
        "classroom-update",
        "teacher",
        "PATCH",
        "/api/classrooms/{edit_classroom}",
    ),
    ("topic-create", "teacher", "POST", "/api/topics"),
    (
        "topic-update",
        "teacher",
        "PATCH",
        "/api/topics/{edit_topic}",
    ),
    ("activity-create", "teacher", "POST", "/api/activities"),
    (
        "activity-update",
        "teacher",
        "PATCH",
        "/api/activities/{edit_activity}",
    ),
    ("book-create", "teacher", "POST", "/api/books"),
    ("book-update", "teacher", "PUT", "/api/books/{book}"),
    (
        "roster-import",
        "teacher",
        "POST",
        "/api/classrooms/{classroom}/roster/import",
    ),
    ("me-update", "student", "PATCH", "/api/me"),
];

fuzz_target!(
    init: { LazyLock::force(&ENV); },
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
