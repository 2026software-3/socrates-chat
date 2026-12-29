//! Language, title, author, and proposal query matching rules for book recommendations.
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;

use crate::books::sources::{BookCandidate, search_key};

use super::super::{knowledge, trace, verification::Resolution};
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

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[doc(hidden)]
pub struct Proposal {
    pub title: String,
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_author: Option<String>,
    // A model cannot opt itself into the server's translation lookup path.
    #[serde(skip)]
    pub translation_lookup: bool,
}

// Only matching uses the shortened form. The full source title is always preserved
// in the AI input and snapshot, including annotations that may identify a derivative.
pub(super) fn book_key(value: &str) -> String {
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

fn main_title(title: &str) -> String {
    let main = edition_title(title, true)
        .split([':', '：'])
        .next()
        .unwrap_or_default();
    book_key(main).replace('硏', "研")
}

// Only exclude explicit guide labels attached to the proposed title. A
// book whose own title includes "analysis" or "guide" is still eligible.
pub(in crate::books::recommendations) fn derivative(proposed: &str, actual: &str) -> bool {
    let target = main_title(proposed);
    let title = book_key(actual).replace('硏', "研");
    if target.is_empty() || !title.contains(&target) || title == book_key(proposed) {
        return false;
    }
    let original = book_key(proposed);
    // "研究" is itself part of many published titles. Only drop explicit
    // studies of the queried title, not arbitrary words containing it.
    if !original.ends_with("研究")
        && (title == format!("{target}研究") || title == format!("{target}之研究"))
    {
        return true;
    }
    [
        "入门",
        "解说",
        "评析",
        "讲解",
        "研究导论",
        "研究指南",
        "introduction to",
        "commentary on",
        "introducción a",
        "comentario sobre",
        "解析",
        "导读",
        "摘要",
        "读书指南",
        "study guide",
        "summary of",
        "guía de estudio",
        "resumen de",
    ]
    .iter()
    .any(|label| {
        let marker = book_key(label);
        !original.contains(&marker)
            && (title.starts_with(&marker)
                || title
                    .strip_prefix(&target)
                    .is_some_and(|suffix| suffix.starts_with(&marker))
                || title.ends_with(&marker))
    })
}

// Search metadata is only a hint. Keep partial and reordered titles for
// authoritative volume lookup. Never use the search language as a veto.
#[doc(hidden)]
pub fn possible_search_title(proposed: &str, actual: &str) -> bool {
    if derivative(proposed, actual) {
        return false;
    }
    let a = main_title(proposed);
    let b = main_title(actual);
    if a.contains(&b) || b.contains(&a) {
        return true;
    }
    // Long Latin titles can share most letters without sharing any words.
    // Require a common stem only when both have several substantial words.
    let stems = |title: &str| {
        title
            .split([':', '：'])
            .next()
            .unwrap_or_default()
            .split(|c: char| !c.is_alphabetic())
            .filter(|word| {
                word.chars().count() >= 4
                    && word
                        .chars()
                        .all(|c| c.is_ascii_alphabetic() || matches!(c, 'À'..='ÿ'))
            })
            .map(|word| word.chars().take(3).collect::<String>().to_lowercase())
            .collect::<HashSet<_>>()
    };
    let left = stems(proposed);
    let right = stems(actual);
    if left.len() >= 2 && right.len() >= 2 && left.is_disjoint(&right) {
        return false;
    }
    let (short, long) = if a.chars().count() <= b.chars().count() {
        (a, b)
    } else {
        (b, a)
    };
    short.chars().filter(|&c| long.contains(c)).count() * 4 >= short.chars().count() * 3
}

#[doc(hidden)]
pub fn title_matches(proposed: &str, actual: &str) -> bool {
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

pub(super) fn authors(s: &str) -> Vec<String> {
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

#[doc(hidden)]
// Only invert a single surname followed by explicit initials. A comma may
// otherwise be a separator between authors. Never expand an initial.
fn inverted_initials(name: &str) -> Option<String> {
    let (family, initials) = name.split_once(',')?;
    let family = family.trim();
    let initials = initials.trim();
    if family.len() < 2
        || !family.chars().all(|c| c.is_ascii_alphabetic())
        || !initials.ends_with('.')
        || !initials.trim_end_matches('.').split('.').all(|s| {
            let s = s.trim();
            s.len() == 1 && s.as_bytes()[0].is_ascii_alphabetic()
        })
    {
        return None;
    }
    Some(format!("{initials} {family}"))
}

pub fn author_matches(proposed: &str, actual: &str) -> bool {
    if inverted_initials(actual).is_some_and(|name| book_key(proposed) == book_key(&name))
        || inverted_initials(proposed).is_some_and(|name| book_key(actual) == book_key(&name))
    {
        return true;
    }
    let expected = authors(proposed);
    let found = authors(actual);
    !expected.is_empty() && expected.iter().all(|name| found.contains(name))
}

// An abbreviated surname is only a hint for the joint identity/relevance review.
// Never match arbitrary substrings or treat a translator as an author.
#[doc(hidden)]
pub fn abbreviated_author(proposed: &str, actual: &str) -> bool {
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

// These hints admit a candidate to a batched review only. Never turn a
// transliteration guess into a verified author or skip the web identity check.
pub(in crate::books::recommendations) fn translated_candidate(
    proposal: &Proposal,
    book: &BookCandidate,
) -> bool {
    let Some(names) = book.authors.as_deref() else {
        return false;
    };
    let title = main_title(&proposal.title);
    let alternate_label = book
        .title
        .strip_prefix(proposal.title.trim())
        .is_some_and(|suffix| {
            suffix.starts_with(char::is_whitespace)
                && suffix.contains("台文版")
                && !suffix.contains("有聲書")
                && suffix.split(['(', '（']).next().is_some_and(|romanized| {
                    romanized.chars().any(char::is_alphabetic)
                        && romanized.chars().all(|c| {
                            c.is_whitespace() || c == '-' || (c.is_alphabetic() && c <= '\u{024f}')
                        })
                })
        });
    if title.is_empty()
        || (!alternate_label && title != main_title(&book.title))
        || derivative(&proposal.title, &book.title)
    {
        return false;
    }
    let proposed = &proposal.author;
    if knowledge::attested_latin_author(names, proposed)
        || knowledge::local_credit(names).is_some_and(|local| author_matches(proposed, local))
        || proposal.original_author.as_ref().is_some_and(|author| {
            author_matches(author, names)
                || abbreviated_author(author, names)
                || knowledge::attested_latin_author(names, author)
        })
    {
        return true;
    }
    let full_name = |s: &str| s.contains(['·', '・', '•', '．', '‧']);
    let han = |s: &str| !s.is_empty() && s.chars().all(|c| matches!(c, '\u{3400}'..='\u{9fff}'));
    let latin = |s: &str| {
        s.split_whitespace().count() >= 2
            && s.chars().all(|c| {
                c.is_alphabetic() && c <= '\u{024f}'
                    || matches!(c, ' ' | '.' | '-' | '＇' | '’' | '\'')
            })
    };
    if authors(proposed).is_empty()
        || proposed.contains([';', '；', '、', '/', '／', '|', '｜', ',', '，'])
    {
        return false;
    }
    let author = book_key(proposed);
    let surname = proposed
        .rsplit(['·', '・', '•', '．', '‧'])
        .next()
        .map(book_key)
        .unwrap_or_default();
    for credit in names.split([';', '；', '、', '/', '／', '|', '｜']) {
        let credit = credit.trim();
        if authors(credit).is_empty() {
            break;
        }
        let credit = match credit.split_once([':', '：']) {
            Some(("作者" | "原著" | "著者" | "原作者" | "author", name)) => name.trim(),
            Some(_) => break,
            None => credit,
        };
        if credit.contains([',', '，']) {
            continue;
        }
        let name = knowledge::local_credit(credit).unwrap_or(credit);
        if abbreviated_author(name, proposed) || abbreviated_author(proposed, name) {
            return true;
        }
        let key = book_key(name);
        // Keep the complete given name and surname. Middle-name translations
        // can vary, e.g. 斯圖亞特 / 史都華. This is never an exact match.
        let parts = |s: &str| {
            s.split(['·', '・', '•', '．', '‧'])
                .map(book_key)
                .collect::<Vec<_>>()
        };
        let (left, right) = (parts(proposed), parts(name));
        if left.len() >= 2
            && right.len() >= 2
            && (left.len() >= 3 || right.len() >= 3)
            && !left[0].is_empty()
            && left.first() == right.first()
            && left.last() == right.last()
            && surname.chars().count() >= 2
            && han(&author)
            && han(&key)
        {
            return true;
        }
        if (han(&author) && full_name(proposed) && latin(name))
            || (latin(proposed) && full_name(name) && han(&key))
        {
            return true;
        }
        // Regional transliterations such as 休謨/休姆 and 梅青格/梅辛格.
        if full_name(proposed)
            && han(&surname)
            && han(&key)
            && surname.chars().count() >= 2
            && surname.chars().count() == key.chars().count()
            && surname.chars().next() == key.chars().next()
            && surname
                .chars()
                .zip(key.chars())
                .filter(|(a, b)| a != b)
                .count()
                == 1
        {
            return true;
        }
    }
    false
}

// Only send checked public metadata. Keep the original order and deduplicate
// identical strings (e.g. a title with the same spelling in both scripts).
#[doc(hidden)]
pub(super) fn google_query_key(query: &str) -> String {
    let canonical;
    let query = if let Some((title, author)) =
        query.strip_suffix('"').and_then(|q| q.split_once("\" \""))
        && let Some(normal) = inverted_initials(author)
    {
        canonical = format!("{title}\" \"{normal}\"");
        &canonical
    } else {
        query
    };
    hanconv::t2s(search_key(
        &query.replace([':', '：', '—', '–'], " ").replace(". ", " "),
    ))
}

#[doc(hidden)]
pub fn lookup_queries(
    resolution: &Resolution,
    original: &Proposal,
    google: bool,
) -> Result<Vec<String>, &'static str> {
    let key = |q: &str| {
        if google {
            google_query_key(q)
        } else {
            search_key(q)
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
    let corrected = if google
        && google_query_key(&original.title) == google_query_key(&resolution.proposal.title)
    {
        title
    } else {
        edition_title(&resolution.proposal.title, false)
            .split([':', '：'])
            .next()
            .unwrap_or_default()
            .trim()
    };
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
                ..Default::default()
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
    // Spend extra calls only after localized queries have no viable edition.
    if let Some(author) = &original.original_author {
        // After the local title and bare-title probes, try the actual original
        // before combining a translated title with a foreign author credit.
        let mut titles: Vec<_> = std::iter::once(&original.title)
            .chain(original.original_title.iter())
            .collect();
        if google {
            titles.reverse();
        }
        for title in titles {
            let query = Proposal {
                title: title.clone(),
                author: author.clone(),
                ..Default::default()
            }
            .query()?;
            if !queries.iter().any(|q| key(q) == key(&query)) {
                queries.push(query);
            }
        }
    }
    Ok(queries)
}

/// Why a public book name may not be sent to a book source.
fn outbound_issue(value: &str, limit: usize) -> Option<&'static str> {
    if value.trim().is_empty() {
        Some("empty")
    } else if value.chars().count() > limit {
        Some("too_long")
    } else if value.chars().any(char::is_control) {
        Some("control")
    } else if value.contains("://") {
        Some("url")
    } else if value.contains('@') {
        Some("at_sign")
    } else if value.contains(['[', ']']) {
        Some("brackets")
    } else if value.contains(['/', '\\']) {
        Some("slash")
    } else if crate::ai::pii::mask(value.to_owned()) != value {
        Some("pii")
    } else {
        None
    }
}

impl Proposal {
    /// The original names are optional hints, so a bad one counts as unknown.
    pub(super) fn drop_unusable_original(&mut self) {
        for (field, value, limit) in [
            ("original_title", &mut self.original_title, 240),
            ("original_author", &mut self.original_author, 120),
        ] {
            if let Some(reason) = value.as_deref().and_then(|v| outbound_issue(v, limit)) {
                trace::record(
                    "original_name_dropped",
                    json!({"field":field,"reason":reason}),
                );
                *value = None;
            }
        }
    }

    pub(in crate::books::recommendations) fn original_work(&self) -> Option<Self> {
        Some(Self {
            title: self.original_title.clone()?,
            author: self.original_author.clone()?,
            ..Default::default()
        })
    }

    pub(super) fn query_issue(&self) -> Option<(&'static str, &'static str)> {
        for (field, value, limit) in [
            ("title", Some(&self.title), 240),
            ("author", Some(&self.author), 120),
            ("original_title", self.original_title.as_ref(), 240),
            ("original_author", self.original_author.as_ref(), 120),
        ] {
            if let Some(reason) = value.and_then(|v| outbound_issue(v, limit)) {
                return Some((field, reason));
            }
        }
        None
    }

    pub(in crate::books::recommendations) fn query(&self) -> Result<String, &'static str> {
        if let Some((field, reason)) = self.query_issue() {
            trace::record("unsafe_query", json!({"field":field,"reason":reason}));
            return Err(INVALID_OUTPUT);
        }
        let title = self.title.trim();
        let title = title
            .strip_prefix('《')
            .and_then(|s| s.strip_suffix('》'))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(title);
        Ok(format!(
            "\"{}\" \"{}\"",
            title.replace('"', " ").trim(),
            self.author.replace('"', " ").trim()
        ))
    }

    #[doc(hidden)]
    // A catalogued original may add an article and the exact author credit.
    // This is only an identity-review hint, never proof of a translation.
    pub(in crate::books::recommendations) fn english_variant(
        &self,
        book: &crate::books::sources::BookCandidate,
    ) -> bool {
        if !book
            .language
            .as_deref()
            .is_some_and(|l| native_language_matches(l, "en"))
            || !book
                .authors
                .as_deref()
                .is_some_and(|a| author_matches(&self.author, a))
            || self.title.split_whitespace().nth(1).is_none()
            || derivative(&self.title, &book.title)
        {
            return false;
        }
        let title = search_key(&self.title);
        let actual = search_key(&book.title);
        let bare = actual.strip_prefix("the ").unwrap_or(&actual);
        let expected = title.strip_prefix("the ").unwrap_or(&title);
        bare == expected
            || bare.strip_suffix(&format!(" of {}", search_key(&self.author))) == Some(expected)
    }

    pub fn matches(&self, book: &BookCandidate) -> bool {
        title_matches(&self.title, &book.title)
            && book
                .authors
                .as_deref()
                .is_some_and(|names| author_matches(&self.author, names))
    }
}
