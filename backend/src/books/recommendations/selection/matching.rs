//! Language, title, author, and proposal query matching rules for book recommendations.
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::books::{collapse_lower, sources::BookCandidate};

use super::super::{trace, verification::Resolution};
use super::INVALID_OUTPUT;

/// Lowercased alphanumeric characters only, for comparing titles and authors.
pub(in crate::books::recommendations) fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(in crate::books::recommendations) fn language_codes(
    language: &str,
) -> (&'static [&'static str], Option<&'static str>) {
    match language {
        "zh-TW" => (
            &[
                // Generic Chinese in ISO 639-1 and ISO 639-2, with no script specified.
                "zh",
                "chi",
                "zho",
                "zh-tw",
                "zh-hk",
                "zh-mo",
                "zh-hant",
                "中文",
                "繁體中文",
                "正體中文",
                "繁體",
            ],
            Some("zh-hant-"),
        ),
        "en" => (&["en", "eng", "英文", "英語", "english"], Some("en-")),
        "es" => (
            &[
                "es",
                "spa",
                "西文",
                "西班牙文",
                "西班牙語",
                "spanish",
                "español",
            ],
            Some("es-"),
        ),
        _ => (&[], None),
    }
}

pub(in crate::books::recommendations) fn language_matches(value: &str, language: &str) -> bool {
    native_language_matches(value, language)
        || (matches!(language, "zh-TW" | "es") && native_language_matches(value, "en"))
}

pub(super) fn native_language_matches(value: &str, language: &str) -> bool {
    let code = value.trim().to_lowercase().replace('_', "-");
    let (aliases, prefix) = language_codes(language);
    aliases.contains(&code.as_str()) || prefix.is_some_and(|prefix| code.starts_with(prefix))
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::books::recommendations) struct Proposal {
    pub(in crate::books::recommendations) title: String,
    pub(in crate::books::recommendations) author: String,
}

// Only matching uses the shortened form. The full source title is always preserved
// in the AI input and snapshot, including annotations that may identify a derivative.
fn book_key(value: &str) -> String {
    normalized(&hanconv::t2s(value)).replace('觧', "解")
}

fn edition_title(value: &str, from_api: bool) -> &str {
    let mut title = value.trim();
    loop {
        if let Some(inner) = title.strip_prefix('《').and_then(|s| s.strip_suffix('》')) {
            title = inner.trim();
            continue;
        }
        let Some((open, main, note)) = [('【', '】'), ('（', '）'), ('(', ')')]
            .into_iter()
            .find_map(|(open, close)| {
                title
                    .strip_suffix(close)?
                    .rsplit_once(open)
                    .map(|(m, n)| (open, m, n.trim()))
            })
        else {
            break;
        };
        let simple = hanconv::t2s(note);
        let set = simple
            .strip_prefix('全')
            .and_then(|s| s.strip_suffix(['册', '卷']))
            .is_some_and(|count| {
                !count.is_empty()
                    && count
                        .chars()
                        .all(|c| "0123456789一二三四五六七八九十百两".contains(c))
            });
        if !(set
            || (open == '【' && from_api)
            || ["系列", "丛书", "文库", "新版", "修订版", "再版", "典藏版"]
                .iter()
                .any(|tag| simple.ends_with(tag)))
        {
            break;
        }
        title = main.trim();
    }
    title
}

// Search metadata is only a hint. Keep partial and reordered titles for
// authoritative volume lookup. Never use the search language as a veto.
pub(in crate::books) fn possible_search_title(proposed: &str, actual: &str) -> bool {
    fn main_title(s: &str) -> String {
        book_key(
            edition_title(s, true)
                .split([':', '：'])
                .next()
                .unwrap_or_default(),
        )
    }
    let a = main_title(proposed);
    let b = main_title(actual);
    if a.contains(&b) || b.contains(&a) {
        return true;
    }
    let (short, long) = if a.chars().count() <= b.chars().count() {
        (a, b)
    } else {
        (b, a)
    };
    short.chars().filter(|&c| long.contains(c)).count() * 4 >= short.chars().count() * 3
}

pub(in crate::books::recommendations) fn title_matches(proposed: &str, actual: &str) -> bool {
    fn parts(value: &str, from_api: bool) -> (String, Option<String>) {
        let title = edition_title(value, from_api);
        title.split_once([':', '：']).map_or_else(
            || (book_key(title), None),
            |(main, sub)| (book_key(main), Some(book_key(sub))),
        )
    }
    let (left, a) = parts(proposed, false);
    let (right, b) = parts(actual, true);
    // If both sides include the same edition label, do not strip it from
    // only the API title. The model still sees both complete titles.
    !left.is_empty()
        && ((left == right && (a.is_none() || b.is_none() || a == b))
            || (actual.trim().ends_with('】') && (left, a) == parts(actual, false)))
}

fn authors(s: &str) -> Vec<String> {
    let mut names = Vec::new();
    for item in s.split([';', '；', '、', '/', '／', '|', '｜', ',', '，']) {
        let item = item.trim();
        let lower = item.to_lowercase();
        if [
            "譯者",
            "译者",
            "翻譯",
            "翻译",
            "編者",
            "编者",
            "主編",
            "主编",
            "繪者",
            "绘者",
            "translator",
            "editor",
        ]
        .iter()
        .any(|role| lower.starts_with(role))
        {
            break;
        }
        let name = item.split_once([':', '：']).map_or(item, |(role, value)| {
            match role.trim().to_lowercase().as_str() {
                "作者" | "著者" | "原著" | "原作者" | "author" => value,
                _ => item,
            }
        });
        let key = book_key(name);
        if !key.is_empty() {
            names.push(key);
        }
    }
    names
}

pub(super) fn author_matches(proposed: &str, actual: &str) -> bool {
    let expected = authors(proposed);
    let found = authors(actual);
    !expected.is_empty() && expected.iter().all(|name| found.contains(name))
}

// An abbreviated surname is only a hint for the joint identity/relevance review.
// Never match arbitrary substrings or treat a translator as an author.
pub(in crate::books::recommendations) fn abbreviated_author(proposed: &str, actual: &str) -> bool {
    if proposed.contains([
        ',', '，', ';', '；', '、', '/', '／', '|', '｜', '(', '（', ')', '）',
    ]) {
        return false;
    }
    let Some((_, surname)) = proposed.trim().rsplit_once([' ', '·', '・', '•', '．']) else {
        return false;
    };
    let key = book_key(surname);
    key.chars().count() >= 2 && authors(actual).contains(&key)
}

// Only send checked public metadata. Keep the original order and deduplicate
// identical strings (e.g. a title with the same spelling in both scripts).
pub(super) fn lookup_queries(
    resolution: &Resolution,
    original: &Proposal,
    google: bool,
) -> Result<Vec<String>, &'static str> {
    let key = |q: &str| {
        if google {
            hanconv::t2s(collapse_lower(q))
        } else {
            collapse_lower(q)
        }
    };
    let mut queries = vec![resolution.query()?];
    if resolution.has_isbn() {
        return Ok(queries);
    }
    let original_query = original.query()?;
    if key(&queries[0]) != key(&original_query) {
        queries.push(original_query);
    }
    let title = edition_title(&original.title, false)
        .split([':', '：'])
        .next()
        .unwrap_or_default()
        .trim();
    let corrected = edition_title(&resolution.proposal.title, false)
        .split([':', '：'])
        .next()
        .unwrap_or_default()
        .trim();
    for value in [
        title.to_owned(),
        corrected.to_owned(),
        hanconv::t2s(title),
        hanconv::s2t(title),
    ] {
        let clean = value.replace('"', " ");
        let clean = clean.trim();
        if book_key(clean).chars().count() < 2
            || (Proposal {
                title: clean.into(),
                author: original.author.clone(),
            })
            .query_issue()
            .is_some()
        {
            continue;
        }
        let query = format!("\"{clean}\"");
        if !queries.iter().any(|q| key(q) == key(&query)) {
            queries.push(query);
        }
    }
    Ok(queries)
}

impl Proposal {
    fn query_issue(&self) -> Option<(&'static str, &'static str)> {
        for (field, value, limit) in [("title", &self.title, 240), ("author", &self.author, 120)] {
            let reason = if value.trim().is_empty() {
                "empty"
            } else if value.chars().count() > limit {
                "too_long"
            } else if value.chars().any(char::is_control) {
                "control"
            } else if value.contains("://") {
                "url"
            } else if value.contains('@') {
                "at_sign"
            } else if value.contains(['[', ']']) {
                "brackets"
            } else if value.contains(['/', '\\']) {
                "slash"
            } else if crate::ai::pii::mask(value.clone()) != *value {
                "pii"
            } else {
                continue;
            };
            return Some((field, reason));
        }
        None
    }

    pub(in crate::books::recommendations) fn query(&self) -> Result<String, &'static str> {
        if let Some((field, reason)) = self.query_issue() {
            trace::record("unsafe_query", json!({"field":field,"reason":reason}));
            return Err(INVALID_OUTPUT);
        }
        Ok(format!(
            "\"{}\" \"{}\"",
            self.title.replace('"', " ").trim(),
            self.author.replace('"', " ").trim()
        ))
    }

    pub(in crate::books::recommendations) fn matches(&self, book: &BookCandidate) -> bool {
        title_matches(&self.title, &book.title)
            && book
                .authors
                .as_deref()
                .is_some_and(|names| author_matches(&self.author, names))
    }
}
