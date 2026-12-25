#![no_main]

use axum::extract::Query;
use libfuzzer_sys::fuzz_target;
use socrates_chat_backend::pagination::{Pagination, like_pattern, search_term};

fuzz_target!(|text: &str| {
    if let Ok(uri) = format!("/api/x?{text}").parse()
        && let Ok(Query(page)) = Query::<Pagination>::try_from_uri(&uri)
    {
        if let Ok(limit) = page.limit() {
            assert!((1..=200).contains(&limit));
        }
        let _ = page.cursor::<(String, String)>("activities");
    }
    if let Ok(Some(term)) = search_term(Some(text)) {
        let pattern = like_pattern(term);
        let inner = &pattern[1..pattern.len() - 1];
        assert_eq!(unescape(inner).as_deref(), Some(term));
    }
});

/// 還原 `like_pattern` 的跳脫；出現沒跳脫的萬用字元就回 `None`。
fn unescape(pattern: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next()?),
            '%' | '_' => return None,
            c => out.push(c),
        }
    }
    Some(out)
}
