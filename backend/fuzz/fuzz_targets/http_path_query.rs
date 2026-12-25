#![no_main]
//! 輸入格式：`<admin|teacher|student> <路徑與 query>`，一律送 GET。

use std::sync::LazyLock;

use axum::{
    body::Body,
    http::{Request, header},
};
use libfuzzer_sys::{Corpus, fuzz_target};
use socrates_chat_fuzz::{Env, api_uri};

static ENV: LazyLock<Env> = LazyLock::new(|| Env::new("http_path_query"));

fuzz_target!(
    init: { LazyLock::force(&ENV); },
    |text: &str| -> Corpus {
        let Some((role, target)) = text.split_once(' ') else {
            return Corpus::Reject;
        };
        let (Some(cookie), Some(uri)) = (ENV.cookie(role), api_uri(&ENV.fill(target))) else {
            return Corpus::Reject;
        };
        // 測試環境沒有設定語音服務，這個端點依設計回 503
        if uri.path().ends_with("/voice") {
            return Corpus::Reject;
        }
        let req = Request::get(uri)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        ENV.send(req);
        Corpus::Keep
    }
);
