#![no_main]
//! 未登入就能到達的登入路徑。輸入格式：第一行 `<方法> <路徑與 query>`，第二行 Cookie，
//! 第三行 Accept-Language，其餘是 body。

use std::sync::LazyLock;

use axum::{
    body::Body,
    http::{HeaderValue, Request, header},
};
use libfuzzer_sys::{Corpus, fuzz_target};
use socrates_chat_fuzz::{Env, api_uri};

static ENV: LazyLock<Env> = LazyLock::new(|| Env::new("http_auth"));

const PATHS: [&str; 4] = [
    "/api/auth/login",
    "/api/auth/google/login",
    "/api/auth/google/callback",
    "/api/me",
];

fuzz_target!(
    init: { LazyLock::force(&ENV); },
    |text: &str| -> Corpus {
        run(text).map_or(Corpus::Reject, |()| Corpus::Keep)
    }
);

fn run(text: &str) -> Option<()> {
    let mut lines = text.splitn(4, '\n');
    let (method, target) = lines.next()?.split_once(' ')?;
    let uri = api_uri(target).filter(|uri| PATHS.contains(&uri.path()))?;
    let cookie = HeaderValue::from_str(lines.next()?).ok()?;
    let language = HeaderValue::from_str(lines.next()?).ok()?;
    let body = lines.next()?.to_owned();
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::ORIGIN, "https://app.test")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, cookie)
        .header(header::ACCEPT_LANGUAGE, language)
        .body(Body::from(body))
        .ok()?;
    ENV.send(req);
    Some(())
}
