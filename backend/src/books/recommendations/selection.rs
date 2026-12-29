use crate::books::sources::search_key;
use futures_util::{FutureExt, StreamExt, TryStreamExt, stream};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;
use uuid::Uuid;

use crate::{
    AppState,
    ai::{AiError, ChatRole, ChatTurn, StructuredRequest},
    books::sources::{
        BookSourceError, GoogleBatch, RecommendationEdition, RecommendationSource, isbn13,
    },
    books::store::BookWork,
    observability::diagnostics::AiActivity,
};

use super::store::Source;
use super::{Edition, Recommendation, RecommendationCategory};
use super::{LookupMode, ProposalMode, trace};

pub(super) const MAX_RECOMMENDATIONS: usize = 5;
const CONTENT_LIMITS: [usize; 9] = [16000, 8000, 4000, 2000, 1000, 500, 250, 128, 0];
pub(super) const SEARCH_CONCURRENCY: usize = 3;
const MAX_INPUT_BYTES: usize = 48_000;

pub(super) const AI_FAILED: &str = "recommendation_ai_failed";
pub(super) const INVALID_OUTPUT: &str = "recommendation_invalid_output";
pub(super) const SOURCE_FAILED: &str = "book_source_unavailable";

impl Edition {
    fn matches(&self, language: &str) -> bool {
        self.language
            .as_deref()
            .is_some_and(|value| language_matches(value, language))
    }

    fn is_native(&self, language: &str) -> bool {
        self.language
            .as_deref()
            .is_some_and(|value| native_language_matches(value, language))
    }
}

/// Lowercased alphanumeric characters only, for comparing titles and authors.
pub(super) fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(super) fn language_codes(language: &str) -> (&'static [&'static str], Option<&'static str>) {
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

pub(super) fn language_matches(value: &str, language: &str) -> bool {
    native_language_matches(value, language)
        || (matches!(language, "zh-TW" | "es") && native_language_matches(value, "en"))
}

fn native_language_matches(value: &str, language: &str) -> bool {
    let code = value.trim().to_lowercase().replace('_', "-");
    let (aliases, prefix) = language_codes(language);
    aliases.contains(&code.as_str()) || prefix.is_some_and(|prefix| code.starts_with(prefix))
}

#[derive(Clone)]
pub(super) struct Candidate {
    pub(super) work_id: Option<Uuid>,
    pub(super) category: RecommendationCategory,
    pub(super) teacher_recommended: bool,
    pub(super) editions: Vec<Edition>,
    identity_review: bool,
    proposal: Option<Proposal>,
    verification: Option<Value>,
    source_editions: Vec<RecommendationEdition>,
    // Catalog-linked alternatives are local lookup keys only, never prompt input.
    alternate_names: Vec<(String, String)>,
    pub(super) web_content: Vec<crate::books::web_search::WebBookPage>,
}

impl Candidate {
    pub(super) fn priority(&self, language: &str) -> (bool, bool) {
        (
            !has_native_edition(&self.editions, language),
            !self.teacher_recommended,
        )
    }

    pub(super) fn from_work(
        work: BookWork,
        teacher_recommended: bool,
        language: &str,
    ) -> Option<Self> {
        let mut candidate = Self {
            web_content: Vec::new(),
            identity_review: false,
            proposal: None,
            verification: None,
            source_editions: Vec::new(),
            alternate_names: Vec::new(),
            work_id: Some(work.id),
            category: RecommendationCategory::TeacherList,
            teacher_recommended,
            editions: if work.is_active {
                work.editions
                    .into_iter()
                    .filter(|edition| edition.is_active)
                    .map(|mut book| {
                        book.description = book
                            .description
                            .as_deref()
                            .and_then(crate::books::description::plain);
                        Edition::from(book)
                    })
                    .collect()
            } else {
                Vec::new()
            },
        };
        candidate
            .editions
            .retain(|edition| edition.matches(language));
        if has_native_edition(&candidate.editions, language) {
            candidate.alternate_names = candidate
                .editions
                .iter()
                .filter(|e| !e.is_native(language))
                .filter_map(|e| Some((book_key(&e.title), e.authors.clone()?)))
                .collect();
        }
        prefer_native_editions(&mut candidate.editions, language);
        (!candidate.editions.is_empty()).then_some(candidate)
    }
}

fn has_native_edition(editions: &[Edition], language: &str) -> bool {
    editions.iter().any(|edition| edition.is_native(language))
}

fn prefer_native_editions(editions: &mut Vec<Edition>, language: &str) {
    if has_native_edition(editions, language) {
        editions.retain(|edition| edition.is_native(language));
    }
}

fn finalize(mut books: Vec<Recommendation>, language: &str) -> Vec<Recommendation> {
    // One point more than the largest source bonus, so equal relevance
    // favors the discussion language even against a teacher pick.
    const LANGUAGE_BONUS: u8 = 6;
    for book in &mut books {
        prefer_native_editions(&mut book.editions, language);
    }
    // Keep the best verified translation in place of its English original.
    // Stable sort preserves the model order when both scores tie.
    books.sort_by_key(|book| {
        let source_bonus = if book.teacher_recommended || book.translated_work.is_some() {
            5
        } else if matches!(book.source, RecommendationCategory::TeacherList) {
            2
        } else {
            0
        };
        let language_bonus = if has_native_edition(&book.editions, language) {
            LANGUAGE_BONUS
        } else {
            0
        };
        std::cmp::Reverse((book.score + source_bonus + language_bonus, book.score))
    });
    // Original keys come only from a translation attested by a published edition.
    let mut originals = Vec::new();
    books.retain(|book| {
        let Some(original) = &book.translated_from else {
            return true;
        };
        if originals.iter().any(|p: &Proposal| {
            book_key(&p.title) == book_key(&original.title)
                && authors(&p.author) == authors(&original.author)
        }) {
            return false;
        }
        originals.push(original.clone());
        true
    });
    books.retain(|book| {
        has_native_edition(&book.editions, language)
            || !originals
                .iter()
                .any(|p| book.editions.iter().any(|e| matches_published_name(e, p)))
    });
    books.truncate(MAX_RECOMMENDATIONS);
    if trace::enabled() {
        trace::record(
            "selection_final",
            json!({"language":language,"books":trace::books(&books)}),
        );
    }
    books
}

fn same_edition(first: &Edition, second: &Edition) -> bool {
    first
        .isbn
        .as_deref()
        .and_then(isbn13)
        .is_some_and(|isbn| second.isbn.as_deref().and_then(isbn13).as_ref() == Some(&isbn))
        || first
            .external_sources
            .iter()
            .any(|source| second.external_sources.contains(source))
}

fn shares_edition(first: &[Edition], second: &[Edition]) -> bool {
    first
        .iter()
        .any(|edition| second.iter().any(|other| same_edition(edition, other)))
}

pub(super) fn external_candidates(
    books: Vec<RecommendationEdition>,
    category: RecommendationCategory,
    local: &[Candidate],
    language: &str,
) -> Vec<Candidate> {
    let mut groups: Vec<(Option<String>, Candidate)> = Vec::new();
    for source_edition in books {
        let work_id = source_edition.work_id.clone();
        let Some(edition) = Edition::from_external(source_edition.book.clone(), category) else {
            continue;
        };
        let edition_slice = std::slice::from_ref(&edition);
        if !edition.matches(language)
            || local
                .iter()
                .any(|candidate| shares_edition(edition_slice, &candidate.editions))
            || groups
                .iter()
                .any(|(_, candidate)| shares_edition(edition_slice, &candidate.editions))
        {
            continue;
        }
        if let Some((_, group)) = groups
            .iter_mut()
            .find(|(key, _)| key.is_some() && *key == work_id)
        {
            group.editions.push(edition);
            group.source_editions.push(source_edition);
        } else {
            groups.push((
                work_id,
                Candidate {
                    web_content: Vec::new(),
                    identity_review: false,
                    proposal: None,
                    verification: None,
                    work_id: None,
                    category,
                    teacher_recommended: false,
                    editions: vec![edition],
                    source_editions: vec![source_edition],
                    alternate_names: Vec::new(),
                },
            ));
        }
    }
    groups
        .into_iter()
        .map(|(_, mut group)| {
            prefer_native_editions(&mut group.editions, language);
            group
        })
        .collect()
}

const PROMPT: &str = include_str!("selection_prompt.txt");

fn selection_prompt(phase: Phase, mode: ProposalMode) -> String {
    let independent = phase == Phase::Proposals;
    let template = if independent {
        include_str!("proposal_prompt.txt")
    } else {
        PROMPT
    };
    let focus = include_str!("focus.txt");
    format!(
        "{}\n{focus}",
        template.replace("{{PROPOSAL_RULE}}", mode.instruction(independent))
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    #[serde(default)]
    passage_ids: Vec<usize>,
    score: u8,
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choices {
    #[serde(default)]
    translation_ids: Vec<String>,
    #[serde(default)]
    rejections: Vec<Rejection>,
    picks: Vec<Pick>,
    #[serde(default)]
    verified_ids: Vec<String>,
    proposals: Vec<Proposal>,
    #[serde(default)]
    content_requests: Vec<String>,
}

#[derive(Deserialize)]
struct Rejection {
    id: String,
    reason: String,
}

const REASONS: &[&str] = &[
    "identity_uncertain",
    "author_conflict",
    "different_work",
    "derivative",
    "low_relevance",
    "duplicate",
    "language_preference",
    "rank_limit",
];

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    pub(super) title: String,
    pub(super) author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) original_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) original_author: Option<String>,
    // A model cannot opt itself into the server's translation lookup path.
    #[serde(skip)]
    pub(super) translation_lookup: bool,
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

fn main_title(title: &str) -> String {
    let main = edition_title(title, true)
        .split([':', '：'])
        .next()
        .unwrap_or_default();
    book_key(main).replace('硏', "研")
}

// Only exclude explicit guide labels attached to the proposed title. A
// book whose own title includes "analysis" or "guide" is still eligible.
pub(super) fn derivative(proposed: &str, actual: &str) -> bool {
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
pub(in crate::books) fn possible_search_title(proposed: &str, actual: &str) -> bool {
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

pub(in crate::books) fn title_matches(proposed: &str, actual: &str) -> bool {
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

fn author_matches(proposed: &str, actual: &str) -> bool {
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
pub(super) fn abbreviated_author(proposed: &str, actual: &str) -> bool {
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
pub(super) fn translated_candidate(
    proposal: &Proposal,
    book: &crate::books::sources::BookCandidate,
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
    if super::knowledge::attested_latin_author(names, proposed)
        || super::knowledge::local_credit(names)
            .is_some_and(|local| author_matches(proposed, local))
        || proposal.original_author.as_ref().is_some_and(|author| {
            author_matches(author, names)
                || abbreviated_author(author, names)
                || super::knowledge::attested_latin_author(names, author)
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
        let name = super::knowledge::local_credit(credit).unwrap_or(credit);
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
// Preserve quoted field boundaries and the exact outbound string. Only
// compare equivalent subtitle separators, never collapse title and author.
fn google_query_key(query: &str) -> String {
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

fn lookup_queries(
    resolution: &super::verification::Resolution,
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

/// Proposals that may be looked up, and why any nomination was lost.
#[derive(Default)]
struct Nominations {
    proposals: Vec<Proposal>,
    error: Option<&'static str>,
}

impl Nominations {
    fn failed(error: &'static str) -> Self {
        Self {
            proposals: Vec::new(),
            error: Some(error),
        }
    }

    /// Skip a proposal whose title or author may not leave for a book source.
    fn check(proposals: Vec<Proposal>) -> Self {
        if proposals.len() > MAX_RECOMMENDATIONS {
            return Self::failed(INVALID_OUTPUT);
        }
        let mut checked = Self::default();
        for mut proposal in proposals {
            proposal.drop_unusable_original();
            match proposal.query() {
                Ok(_) => checked.proposals.push(proposal),
                Err(code) => checked.error = Some(code),
            }
        }
        checked
    }
}

impl Proposal {
    /// The original names are optional hints, so a bad one counts as unknown.
    fn drop_unusable_original(&mut self) {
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

    pub(super) fn original_work(&self) -> Option<Self> {
        Some(Self {
            title: self.original_title.clone()?,
            author: self.original_author.clone()?,
            ..Default::default()
        })
    }

    fn query_issue(&self) -> Option<(&'static str, &'static str)> {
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

    pub(super) fn query(&self) -> Result<String, &'static str> {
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

    // A catalogued original may add an article and the exact author credit.
    // This is only an identity-review hint, never proof of a translation.
    pub(super) fn english_variant(&self, book: &crate::books::sources::BookCandidate) -> bool {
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

    pub(super) fn matches(&self, book: &crate::books::sources::BookCandidate) -> bool {
        title_matches(&self.title, &book.title)
            && book
                .authors
                .as_deref()
                .is_some_and(|names| author_matches(&self.author, names))
    }
}

#[derive(Serialize)]
struct Context<'a> {
    topic: &'a str,
    guiding_questions: &'a [String],
    language: &'a str,
    summary: Value,
    dialogue: Option<Value>,
}

fn excerpt(value: &str, limit: usize) -> &str {
    &value[..value.floor_char_boundary(limit)]
}

fn candidate_input(candidates: &[Candidate], content_limit: usize) -> Vec<Value> {
    candidates
        .iter()
        .enumerate()
        .map(|(i, candidate)| {
            // All matching editions remain in the snapshot. Limit the material sent to the model
            // so a large catalog doesn't push out the discussion or saved summary.
            let edition = &candidate.editions[0];
            let mut value=json!({
                "id": i.to_string(),
                "teacher_recommended": candidate.teacher_recommended,
                "proposal": candidate.proposal,
                "identity_review": candidate.identity_review,
                "verification": candidate.verification,
                "isbn": edition.isbn,
                "language": edition.language,
                "title": match candidate.category {
                    RecommendationCategory::TeacherList => excerpt(&edition.title, 240),
                    // Never hide a suffix that identifies a summary or derivative.
                    _ => edition.title.as_str(),
                },
                "authors": edition.authors.as_deref().map(|s| if candidate.proposal.is_some() {s} else {excerpt(s, 100)}),
                "description": edition.description.as_deref().map(|s| excerpt(s, content_limit)),
                "teacher_note": edition.teacher_note.as_deref().map(|s| excerpt(s, content_limit)),
                "saved_content": !candidate.web_content.is_empty(),
                "web_content": candidate.web_content.iter().take(if content_limit == 0 { 0 } else { (content_limit / 1200).clamp(1, 5) }).map(|page| json!({
                    "title":page.title,"url":page.url,"snippet":excerpt(&page.snippet,content_limit)
                })).collect::<Vec<_>>(),
            });
            if let Some(evidence)=&candidate.verification {
                if let Some(title)=evidence["title"].as_str(){
                    value["verified_title_matches"]=json!(title_matches(title,&edition.title));
                }
                if let Some((name,credit))=evidence["author"].as_str().zip(edition.authors.as_deref()){
                    value["verified_author_matches"]=json!(author_matches(name,credit)
                        || super::knowledge::attested_latin_author(credit,name)
                        || super::knowledge::attested_latin_author(name,credit));
                }
            }
            if let Some(original)=candidate.proposal.as_ref().and_then(Proposal::original_work) {
                value["original_title_in_source_description"]=json!(source_mentions_title(candidate,&book_key(&original.title)));
            }
            value
        })
        .collect()
}

fn record_sizes(input: &Value) {
    if !trace::enabled() {
        return;
    }
    for c in input["candidates"].as_array().into_iter().flatten() {
        trace::record(
            "candidate_size",
            json!({"phase":input["phase"],"id":c["id"],"description_bytes":c["description"].as_str().map_or(0,str::len),"candidate_bytes":c.to_string().len()}),
        );
    }
}

fn discussion<'a>(source: &'a Source, turns: &[ChatTurn]) -> Context<'a> {
    let dialogue = turns.iter().map(|turn| json!({
        "role": match turn.role { ChatRole::User => "student", ChatRole::Assistant => "assistant" },
        "content": turn.content
    })).collect::<Vec<_>>();
    Context {
        topic: &source.title,
        guiding_questions: &source.guiding_questions,
        language: &source.language,
        summary: json!({"stance":source.stance, "reasons":source.reasons,"claim":source.claim}),
        dialogue: Some(json!(dialogue)),
    }
}
fn make_request(
    source: &Source,
    turns: &[ChatTurn],
    candidates: &[Candidate],
    phase: Phase,
    mode: ProposalMode,
) -> Result<StructuredRequest, &'static str> {
    let context = discussion(source, turns);
    // Charge the book payload separately so it cannot displace student or assistant turns.
    let max_input = MAX_INPUT_BYTES + json!(context.dialogue).to_string().len();
    let budget = |value: &Value| value.to_string().len() <= max_input;
    let mut input = json!({
        "context": context,
        "candidates": candidate_input(candidates, 16000),
        "phase": phase,
        "content_search_available": true,
        "content_search_complete": false
    });
    let initial_input_bytes = input.to_string().len();
    let mut content_limit = 16000;
    for limit in CONTENT_LIMITS {
        input["candidates"] = json!(candidate_input(candidates, limit));
        content_limit = limit;
        if budget(&input) {
            break;
        }
    }
    trace::record(
        "input_budget",
        json!({
            "phase":phase,
            "initial_input_bytes":initial_input_bytes,"final_input_bytes":input.to_string().len(),
            "max_input_bytes":max_input,"within_budget":budget(&input),
            "dialogue_message_count":turns.len(),
            "dialogue_content_bytes":turns.iter().map(|turn|turn.content.len()).sum::<usize>(),
            "book_content_limit_bytes":content_limit,"dialogue_included":context.dialogue.is_some(),
            "dialogue_omission_reason":if context.dialogue.is_none() {Some("input_budget_exceeded")} else {None}
        }),
    );
    if !budget(&input) {
        return Err(INVALID_OUTPUT);
    }
    Ok(StructuredRequest {
        name: "book_recommendations".into(),
        system: selection_prompt(phase, mode),
        input,
        schema: json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "picks": { "type": "array", "items": {
                    "type": "object", "additionalProperties": false,
                    "properties": { "id": {"type":"string"}, "score":{"type":"integer","minimum":0,"maximum":100} },
                    "required":["id","score"]
                }},
                "verified_ids":{"type":"array","items":{"type":"string"}},
                "content_requests": {"type":"array","maxItems":5,"items":{"type":"string"}},
                "proposals": { "type": "array", "items": {
                    "type": "object", "additionalProperties": false,
                    "properties": {"title": {"type":"string"}, "author": {"type":"string"},
                        "original_title":{"type":["string","null"]},"original_author":{"type":["string","null"]}},
                    "required": ["title", "author","original_title","original_author"]
                }}
            },
            "required":["picks","proposals","content_requests","verified_ids"]
        }),
    })
}

fn materialize(
    choices: Choices,
    candidates: &[Candidate],
) -> Result<(Vec<Recommendation>, Nominations), &'static str> {
    if choices.content_requests.len() > MAX_RECOMMENDATIONS {
        return Err(INVALID_OUTPUT);
    }
    let requested: HashSet<_> = choices
        .content_requests
        .iter()
        .map(|id| {
            id.parse::<usize>()
                .ok()
                .filter(|index| index.to_string() == *id && *index < candidates.len())
                .ok_or(INVALID_OUTPUT)
        })
        .collect::<Result<_, _>>()?;
    let has_picks = !choices.picks.is_empty();
    let mut selected = HashSet::new();
    let mut results = Vec::new();
    for pick in choices.picks {
        if pick.score > 100 {
            return Err(INVALID_OUTPUT);
        }
        let Some(index) = pick
            .id
            .parse::<usize>()
            .ok()
            .filter(|i| i.to_string() == pick.id && *i < candidates.len())
        else {
            continue;
        };
        if !selected.insert(index) {
            continue;
        }
        let candidate = &candidates[index];
        results.push(Recommendation {
            score: pick.score,
            translated_work: None,
            translated_from: None,
            model_confirmed_translation: candidate.proposal.is_some()
                && choices.translation_ids.contains(&pick.id),
            work_id: candidate.work_id,
            source: candidate.category,
            teacher_recommended: candidate.teacher_recommended,
            editions: candidate.editions.clone(),
            web_content: candidate.web_content.clone(),
            needs_content: requested.contains(&index) && candidate.web_content.is_empty(),
            reason: String::new(),
            question: String::new(),
        });
    }
    if has_picks && results.is_empty() {
        return Err(INVALID_OUTPUT);
    }
    results.retain(|book| book.score >= 60);
    Ok((results, Nominations::check(choices.proposals)))
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Catalog,
    External,
    Proposals,
}

// Select original passages, never an LLM paraphrase. Keep the mapping local to
// this request: IDs restart at zero for each candidate and each provider batch.
fn passages(text: &str) -> Vec<&str> {
    if text.len() < 1000 {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        let end = i + ch.len_utf8();
        if end - start >= 320
            && (matches!(ch, '。' | '！' | '？' | '\n')
                || (matches!(ch, '.' | '!' | '?') && text[end..].starts_with(char::is_whitespace)))
        {
            let part = text[start..end].trim();
            if !part.is_empty() {
                parts.push(part);
            }
            start = end;
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn offer_passages(req: &mut StructuredRequest) -> Vec<Vec<String>> {
    let max_input = MAX_INPUT_BYTES + req.input["context"]["dialogue"].to_string().len();
    let mut spare = max_input.saturating_sub(req.input.to_string().len());
    let mut offered = Vec::new();
    for item in req.input["candidates"]
        .as_array_mut()
        .expect("candidate array")
    {
        let text = item["description"].as_str().unwrap_or_default();
        let parts = passages(text);
        if parts.len() < 2 {
            offered.push(Vec::new());
            continue;
        }
        let marked = json!(
            parts
                .iter()
                .enumerate()
                .map(|(id, s)| format!("[{id}] {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let cost = marked
            .to_string()
            .len()
            .saturating_sub(item["description"].to_string().len());
        if cost > spare {
            offered.push(Vec::new());
            continue;
        }
        spare -= cost;
        offered.push(parts.into_iter().map(str::to_owned).collect());
        item["description"] = marked;
    }
    if offered.iter().any(|v| !v.is_empty()) {
        let pick = &mut req.schema["properties"]["picks"]["items"];
        pick["properties"]["passage_ids"] =
            json!({"type":"array","maxItems":3,"items":{"type":"integer","minimum":0}});
        pick["required"]
            .as_array_mut()
            .expect("pick schema")
            .push(json!("passage_ids"));
        req.system.push_str("\nFor each pick with numbered [0], [1], ... description passages, select one to three passage_ids from that book that best support the eventual reading invitation. Preserve context and qualifications, favor substantive arguments over endorsements. Use [] for unnumbered descriptions or when shortening would mislead. Do not write reasons or copy text.");
        trace::record(
            "passage_input",
            json!({"input_bytes":req.input.to_string().len(),"numbered":offered.iter().filter(|v|!v.is_empty()).count()}),
        );
    }
    offered
}

fn use_passages(choices: &Choices, offered: &[Vec<String>], candidates: &mut [Candidate]) {
    for pick in &choices.picks {
        let Ok(index) = pick.id.parse::<usize>() else {
            continue;
        };
        let Some(parts) = offered.get(index) else {
            continue;
        };
        if parts.is_empty() || pick.id != index.to_string() {
            continue;
        }
        let mut ids = pick.passage_ids.clone();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() || ids.len() > 3 || ids.iter().any(|&i| i >= parts.len()) {
            continue;
        }
        let selected = ids
            .iter()
            .map(|&i| parts[i].as_str())
            .collect::<Vec<_>>()
            .join("\n…\n");
        let description = &mut candidates[index].editions[0].description;
        if let Some(full) = description
            && selected.len() < full.len()
            && ids.len() < parts.len()
        {
            trace::record(
                "writing_passages",
                json!({"id":index,"selected":ids.len(),"original_bytes":full.len(),"selected_bytes":selected.len()}),
            );
            *full = selected;
        }
    }
}

async fn complete_choices(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &mut [Candidate],
    phase: Phase,
    content_complete: bool,
) -> Result<Choices, &'static str> {
    let mode = if phase == Phase::External {
        ProposalMode::Conditional
    } else {
        state.config.book_proposal_mode
    };
    let mut req = make_request(source, turns, candidates, phase, mode)
        .inspect_err(|code| trace::record("ai_error", json!({"class":code})))?;
    if phase == Phase::External
        && candidates.iter().any(|c| {
            c.proposal
                .as_ref()
                .and_then(Proposal::original_work)
                .is_some()
        })
    {
        req.schema["properties"]["translation_ids"] =
            json!({"type":"array","items":{"type":"string"}});
        req.schema["required"]
            .as_array_mut()
            .expect("fixed schema")
            .push(json!("translation_ids"));
        req.system.push_str("\nReturn translation_ids only for picks whose supplied edition is positively identified as an unabridged translation of proposal.original_title by proposal.original_author. Require independent support in the supplied public evidence, never the proposal or topic alone. Omit uncertain links, adaptations, and the original edition itself.");
    }
    let offered = if phase == Phase::External {
        offer_passages(&mut req)
    } else {
        Vec::new()
    };
    record_sizes(&req.input);
    req.input["content_search_available"] =
        json!(state.book_web_search.is_some() && phase != Phase::Proposals);
    req.input["content_search_complete"] = json!(content_complete);
    if trace::enabled() {
        if phase != Phase::Proposals {
            req.schema["properties"]["rejections"] = json!({
                "type":"array","items":{"type":"object","additionalProperties":false,
                    "properties":{"id":{"type":"string"},"reason":{"type":"string","enum":REASONS}},
                    "required":["id","reason"]}
            });
            req.schema["required"]
                .as_array_mut()
                .expect("fixed schema")
                .push(json!("rejections"));
            req.system.push_str("\nFor diagnostics return rejections with one ID and the primary reason code for each candidate omitted from picks. For confirmed but unpicked external works still return verified_ids. Use identity_uncertain, author_conflict, different_work or derivative only for unconfirmed identities. Use low_relevance, duplicate, language_preference or rank_limit for confirmed works. Never provide a free-text explanation.");
        }
        trace::record(
            "ai_request",
            json!({"phase":req.input["phase"],"language":source.language,
                "content_search_complete":content_complete,"content_search_available":req.input["content_search_available"],
                "dialogue_included":!req.input["context"]["dialogue"].is_null(),"candidates":candidates.iter().enumerate().map(|(id,c)|json!({"id":id,"teacher_recommended":c.teacher_recommended,"proposal":c.proposal,"editions":c.editions.iter().map(trace::edition).collect::<Vec<_>>()})).collect::<Vec<_>>()}),
        );
    }
    let choices = complete(state, source, req).await?;
    use_passages(&choices, &offered, candidates);
    Ok(choices)
}
async fn complete<T: serde::de::DeserializeOwned + Send>(
    state: &AppState,
    source: &Source,
    req: StructuredRequest,
) -> Result<T, &'static str> {
    let started = std::time::Instant::now();
    let activity = AiActivity::new(
        "book_recommendations",
        Some(source.user_id),
        source.classroom_id,
    )
    .statuses(202, 202);
    let route = state
        .ai_for_conversation(source.classroom_id, Some(source.id))
        .await
        .map_err(|error| {
            activity.record_unreached(state, &error);
            trace::record("ai_error", json!({"class":error.class}));
            AI_FAILED
        })?;
    trace::record("ai_route", json!({"configured_model":route.model}));
    let choices: T = activity
        .run(state, Some(&route.model), 0, async {
            let completion = timeout(state.config.ai_total_timeout, route.ai.complete_json(req))
                .await
                .map_err(|_| AiError::classified(crate::observability::diagnostics::Failure::Timeout))??;
            trace::record("ai_response",json!({"model":completion.model,"duration_ms":started.elapsed().as_millis()}));
            serde_json::from_str(&completion.content).map_err(|_| AiError::invalid_output())
        })
        .await
        .map_err(|error| {
            trace::record("ai_error",json!({"class":error.class,"model":error.model,"provider_attempts":error.provider_attempts,"duration_ms":started.elapsed().as_millis()}));
            if error.class == crate::observability::diagnostics::Failure::InvalidOutput {
                INVALID_OUTPUT
            } else {
                AI_FAILED
            }
        })?;
    Ok(choices)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    items: Vec<Invitation>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Invitation {
    id: String,
    reason: String,
    question: String,
}

fn writing_candidates(books: &[Recommendation]) -> Vec<Candidate> {
    books
        .iter()
        .map(|book| Candidate {
            category: book.source,
            work_id: book.work_id,
            teacher_recommended: book.teacher_recommended,
            editions: book.editions.clone(),
            web_content: book.web_content.clone(),
            proposal: None,
            identity_review: false,
            verification: None,
            source_editions: Vec::new(),
            alternate_names: Vec::new(),
        })
        .collect()
}

fn writing_request(
    context: &Value,
    candidates: &[Candidate],
) -> Result<StructuredRequest, &'static str> {
    let max_input = MAX_INPUT_BYTES + context["dialogue"].to_string().len();
    let mut input = json!({"phase":"writing","context":context});
    for limit in CONTENT_LIMITS {
        let mut books = candidate_input(candidates, limit);
        for book in &mut books {
            // The shortlist is final. Keep reading evidence, not identity checks or ranking flags.
            if let Some(fields) = book.as_object_mut() {
                fields.retain(|key, value| {
                    !value.is_null()
                        && matches!(
                            key.as_str(),
                            "id" | "title"
                                | "authors"
                                | "description"
                                | "teacher_note"
                                | "web_content"
                        )
                });
            }
        }
        input["candidates"] = Value::Array(books);
        if input.to_string().len() <= max_input {
            return Ok(StructuredRequest {
                name: "book_recommendation_reasons".into(),
                system: include_str!("writing_prompt.txt").into(),
                input,
                schema: json!({"type":"object","additionalProperties":false,"required":["items"],
                "properties":{"items":{"type":"array","items":{"type":"object","additionalProperties":false,
                "properties":{"id":{"type":"string"},"reason":{"type":"string"},"question":{"type":"string"}},
                "required":["id","reason","question"]}}}}),
            });
        }
    }
    Err(INVALID_OUTPUT)
}

// Only the backend interpolates book names. Also correct legacy Chinese title
// brackets if a provider copied or translated the title instead of using the marker.
fn render_book_title(text: &str, title: &str) -> String {
    static TITLE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"《[^《》]*》|\[\[TITLE\]\]").expect("fixed book title marker")
    });
    TITLE
        .replace_all(text, |m: &regex::Captures<'_>| {
            if m[0].starts_with('《') {
                format!("《{title}》")
            } else {
                title.to_owned()
            }
        })
        .into_owned()
}

fn apply_writing(books: &mut [Recommendation], written: Written) -> Result<(), &'static str> {
    if written.items.len() != books.len() {
        return Err(INVALID_OUTPUT);
    }
    let mut seen = HashSet::new();
    for item in written.items {
        let id = item.id.parse::<usize>().map_err(|_| INVALID_OUTPUT)?;
        let book = books.get_mut(id).ok_or(INVALID_OUTPUT)?;
        let title = &book.editions.first().ok_or(INVALID_OUTPUT)?.title;
        let reason = render_book_title(item.reason.trim(), title);
        let question = render_book_title(item.question.trim(), title);
        if id.to_string() != item.id
            || !seen.insert(id)
            || reason.is_empty()
            || question.is_empty()
            || reason.chars().count() > 1000
            || question.chars().count() > 500
        {
            return Err(INVALID_OUTPUT);
        }
        book.reason = reason;
        book.question = question;
    }
    Ok(())
}

async fn choose(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &[Candidate],
    external: bool,
) -> Result<(Vec<Recommendation>, Nominations, Vec<usize>), &'static str> {
    let mut candidates = candidates.to_vec();
    super::content::load(&state.pool, &source.language, &mut candidates).await;
    if let Some(digests) = &state.config.book_digests {
        if external {
            digests.load_external(&state.pool, &mut candidates).await;
        } else {
            digests.load(&state.pool, &mut candidates).await;
        }
    }
    let phase = if external {
        Phase::External
    } else {
        Phase::Catalog
    };
    let mut choices = complete_choices(state, source, turns, &mut candidates, phase, false).await?;
    if !external && state.config.book_proposal_mode.separate() {
        choices.proposals.clear();
    }
    if external {
        let targeted = |id: &str| {
            id.parse::<usize>()
                .ok()
                .and_then(|i| candidates.get(i))
                .and_then(|c| c.proposal.as_ref())
                .is_some_and(|p| p.translation_lookup)
        };
        // Translation-only probes require explicit confirmation before
        // ranking or writing an original-to-translation knowledge link.
        choices
            .picks
            .retain(|p| !targeted(&p.id) || choices.translation_ids.contains(&p.id));
        choices.verified_ids.retain(|id| !targeted(id));
    }
    let picked_ids: Vec<_> = choices
        .picks
        .iter()
        .filter_map(|p| {
            p.id.parse::<usize>()
                .ok()
                .filter(|i| *i < candidates.len() && p.id == i.to_string())
        })
        .collect();
    let mut verified = Vec::new();
    if external {
        for &index in &picked_ids {
            if !verified.contains(&index) {
                verified.push(index);
            }
        }
    }
    for id in &choices.verified_ids {
        let index = id.parse::<usize>().map_err(|_| INVALID_OUTPUT)?;
        if !external || index >= candidates.len() || id != &index.to_string() {
            return Err(INVALID_OUTPUT);
        }
        if !verified.contains(&index) {
            verified.push(index);
        }
    }
    if trace::enabled() {
        for (id, candidate) in candidates.iter().enumerate() {
            let reason = if let Some(pick) = choices.picks.iter().find(|p| p.id == id.to_string()) {
                if pick.score >= 60 {
                    continue;
                }
                "below_threshold"
            } else {
                let confirmed = !external || verified.contains(&id);
                choices
                    .rejections
                    .iter()
                    .find(|r| r.id == id.to_string())
                    .map(|r| r.reason.as_str())
                    .filter(|code| {
                        REASONS.contains(code)
                            && confirmed
                                == matches!(
                                    *code,
                                    "low_relevance"
                                        | "duplicate"
                                        | "language_preference"
                                        | "rank_limit"
                                )
                    })
                    .unwrap_or(if confirmed {
                        "not_selected"
                    } else {
                        "identity_unconfirmed"
                    })
            };
            trace::record(
                "candidate_rejected",
                json!({"phase":phase,"id":id,"source":candidate.category,"reason":reason}),
            );
        }
    }
    let raw_pick_count = choices.picks.len();
    let result = materialize(choices, &candidates)
        .inspect_err(|code| trace::record("ai_error", json!({"class":code})))?;
    if trace::enabled() {
        trace::record(
            "ai_selection",
            json!({"verified_ids":verified,"picked_ids":picked_ids,"raw_pick_count":raw_pick_count,"accepted_count":result.0.len(),"proposals":result.1.proposals,"books":trace::books(&result.0)}),
        );
    }
    Ok((result.0, result.1, verified))
}

// The original metadata remains available even after the synopsis is condensed.
fn displayed_edition(candidate: &Candidate) -> Option<&RecommendationEdition> {
    let reference = candidate.editions.first()?.external_sources.first()?;
    candidate
        .source_editions
        .iter()
        .find(|e| e.book.source == reference.source && e.book.source_id == reference.source_id)
}

fn source_mentions_title(candidate: &Candidate, title: &str) -> bool {
    title.chars().count() >= 4
        && displayed_edition(candidate)
            .and_then(|e| e.book.description.as_deref())
            .is_some_and(|d| book_key(d).contains(title))
}

fn matches_published_name(edition: &Edition, name: &Proposal) -> bool {
    book_key(&edition.title) == book_key(&name.title)
        && !derivative(&name.title, &edition.title)
        && edition
            .authors
            .as_deref()
            .is_some_and(|credits| super::knowledge::matches_credit(credits, &name.author))
}

// An exact catalog match saves a lookup, but never establishes a permanent alias.
fn catalog_has_translation(local: &[Candidate], language: &str, proposal: &Proposal) -> bool {
    let title = book_key(&proposal.title);
    if local
        .iter()
        .flat_map(|c| &c.alternate_names)
        .any(|(t, credit)| {
            *t == title && super::knowledge::matches_credit(credit, &proposal.author)
        })
    {
        return true;
    }
    let Some(original) = proposal.original_work() else {
        return false;
    };
    if !matches!(language, "zh-TW" | "es") || book_key(&original.title) == title {
        return false;
    }
    local.iter().any(|work| {
        work.editions
            .iter()
            .any(|edition| edition.is_native(language) && matches_published_name(edition, proposal))
    })
}

fn attested_original(proposal: &Proposal, candidate: &Candidate) -> Option<Proposal> {
    let original = proposal.original_work()?;
    let edition = candidate.editions.first()?;
    let title = book_key(&original.title);
    let author = &original.author;
    let raw = &displayed_edition(candidate)?.book;
    if !source_mentions_title(candidate, &title)
        || (author.split_whitespace().count() < 2 && author.is_ascii())
        || book_key(author).chars().count() < 3
    {
        return None;
    }
    let supported = raw.authors.as_deref().is_some_and(|credit| {
        author_matches(author, credit) || super::knowledge::attested_latin_author(credit, author)
    });
    if !supported
        || title == book_key(&edition.title)
        || derivative(&original.title, &edition.title)
    {
        return None;
    }
    Some(original)
}

// Translation priority is local to this run. Never relabel an external
// edition as teacher-assigned or write a classroom association to shared data.
fn teacher_translation(
    proposal: &Proposal,
    candidate: &Candidate,
    local: &[Candidate],
) -> Option<Uuid> {
    let original = attested_original(proposal, candidate)?;
    let lang = candidate.editions.first()?.language.as_deref()?;
    let mut works = local.iter().filter(|work| {
        work.teacher_recommended
            && work.editions.iter().any(|e| {
                matches_published_name(e, &original)
                    && e.language.as_deref().is_some_and(|other| {
                        ["zh-TW", "es", "en"].iter().any(|l| {
                            native_language_matches(other, l) && !native_language_matches(lang, l)
                        })
                    })
            })
    });
    let id = works.next()?.work_id?;
    works.next().is_none().then_some(id)
}

fn has_native_match(
    batch: &GoogleBatch,
    expected: &Proposal,
    language: &str,
    local: &[Candidate],
    review: bool,
) -> bool {
    batch.books.iter().any(|e| {
        (expected.matches(&e.book) || (review && translated_candidate(expected, &e.book)))
            && Edition::from_external(e.book.clone(), RecommendationCategory::GoogleBooks)
                .is_some_and(|edition| {
                    edition.is_native(language)
                        && !local
                            .iter()
                            .any(|c| shares_edition(std::slice::from_ref(&edition), &c.editions))
                })
    })
}

// Delay the tail only when a usable local-language candidate can go to
// identity review. A rejected provisional match resumes this same search.
async fn google_candidates(
    state: &AppState,
    query: &str,
    expected: &Proposal,
    language: &str,
    local: &[Candidate],
) -> Result<GoogleBatch, BookSourceError> {
    let mut batch = state
        .book_source
        .first_google_for_author(query, &expected.author)
        .await?;
    if batch.tail.is_none() {
        return Ok(batch);
    }
    let reviewable = has_native_match(&batch, expected, language, local, true);
    // A late original-language search can resolve an English fallback.
    // Keep the tail for the existing second pass if identity review fails.
    let original = expected.original_work();
    let target = original
        .as_ref()
        .filter(|o| o.query().as_deref() == Ok(query))
        .unwrap_or(expected);
    let original_hit = batch.books.iter().any(|e| {
        (target.matches(&e.book) || target.english_variant(&e.book))
            && e.book
                .language
                .as_deref()
                .is_some_and(|l| native_language_matches(l, "en") && language_matches(l, language))
            && Edition::from_external(e.book.clone(), RecommendationCategory::GoogleBooks)
                .is_some_and(|edition| {
                    !local
                        .iter()
                        .any(|c| shares_edition(std::slice::from_ref(&edition), &c.editions))
                })
    });
    if !reviewable
        && !original_hit
        && let Some(tail) = batch.tail.take()
    {
        batch
            .books
            .extend(state.book_source.remaining_google_details(tail).await?);
    }
    Ok(batch)
}

// Take one unused proposal slot in retrieval order. Never displace a model
// proposal or search with a teacher note, discussion text or a guessed title.
fn add_translation_lookup(local: &[Candidate], language: &str, proposals: &mut Vec<Proposal>) {
    if !matches!(language, "zh-TW" | "es") || proposals.len() >= MAX_RECOMMENDATIONS {
        return;
    }
    for work in local
        .iter()
        .filter(|c| c.teacher_recommended && !has_native_edition(&c.editions, language))
    {
        for edition in &work.editions {
            let Some(author) = edition.authors.as_ref() else {
                continue;
            };
            if !edition.is_native("en")
                || author.split_whitespace().count() < 2
                || authors(author).len() != 1
                || book_key(&edition.title).chars().count() < 4
                || proposals.iter().any(|p| {
                    title_matches(&p.title, &edition.title)
                        || p.original_title
                            .as_ref()
                            .is_some_and(|t| title_matches(t, &edition.title))
                })
            {
                continue;
            }
            let proposal = Proposal {
                title: edition.title.clone(),
                author: author.clone(),
                original_title: Some(edition.title.clone()),
                original_author: Some(author.clone()),
                translation_lookup: true,
            };
            if proposal.query_issue().is_none() {
                trace::record("translation_lookup", json!({"language":language}));
                proposals.push(proposal);
                return;
            }
        }
    }
}

async fn independent_proposals(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
) -> Nominations {
    let _timer = trace::stage("independent_nomination");
    let nominations =
        match complete_choices(state, source, turns, &mut [], Phase::Proposals, true).await {
            Ok(extra)
                if extra.content_requests.is_empty()
                    && extra.picks.is_empty()
                    && extra.verified_ids.is_empty() =>
            {
                Nominations::check(extra.proposals)
            }
            Ok(_) => Nominations::failed(INVALID_OUTPUT),
            Err(code) => Nominations::failed(code),
        };
    trace::record(
        "independent_proposals",
        json!({"proposals":nominations.proposals,"error":nominations.error}),
    );
    nominations
}

const GOOGLE_NATIVE_TARGET: usize = 2;

fn enough_google_books(results: &[(usize, Recommendation)], language: &str) -> bool {
    let mut seen = HashSet::new();
    for (_, book) in results {
        if !has_native_edition(&book.editions, language) {
            continue;
        }
        let key = book
            .translated_from
            .as_ref()
            .map(|p| (book_key(&p.title), authors(&p.author)))
            .unwrap_or_else(|| {
                let e = &book.editions[0];
                (
                    book_key(&e.title),
                    authors(e.authors.as_deref().unwrap_or_default()),
                )
            });
        seen.insert(key);
        if seen.len() >= GOOGLE_NATIVE_TARGET {
            return true;
        }
    }
    false
}

struct GoogleSearch {
    prefetched: Option<GoogleBatch>,
    deferred: Vec<String>,
    budget: std::time::Duration,
}

// Give supplementary OL lookups a single shared deadline, including queue time.
// A first recommendation or a full Google outage retains the normal fallback.
fn supplemental_deadline(
    provider: RecommendationSource,
    has_pick: bool,
    google_available: bool,
) -> Option<tokio::time::Instant> {
    (provider == RecommendationSource::OpenLibrary && has_pick && google_available)
        .then(|| tokio::time::Instant::now() + Duration::from_secs(3))
}

async fn external_books(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    shortlist: (&[Candidate], Vec<Proposal>),
    nominations: Nominations,
    catalog_picked: &AtomicBool,
) -> Result<(Vec<Recommendation>, Option<&'static str>), &'static str> {
    let lookup = state.config.book_lookup_mode;
    let (local, suggested) = shortlist;
    let external_lookup = trace::stage("external_lookup");
    let mut searched = HashSet::new();
    let mut proposals: Vec<_> = nominations
        .proposals
        .into_iter()
        .filter(|proposal| {
            searched.insert(google_query_key(
                &proposal.query().expect("validated proposal"),
            ))
        })
        .collect();
    proposals.retain(|proposal| !catalog_has_translation(local, &source.language, proposal));
    add_translation_lookup(local, &source.language, &mut proposals);
    let nominated_count = proposals.len();
    let cache = trace::stage("external_cache");
    let mut cached = Vec::new();
    let mut known = HashSet::new();
    let mut reads = Vec::new();
    for (index, proposal) in proposals.iter().enumerate() {
        reads.push(async move {
            match super::knowledge::find(&state.pool, &source.language, proposal).await {
                Ok(Some(identity)) => {
                    trace::record("external_knowledge_hit", json!({"proposal_index":index}));
                    return (index, true, Some(identity));
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(class=%crate::error::db_error_class(&error),"external book knowledge read failed")
                }
            }
            let found = if matches!(lookup, LookupMode::BraveFirst | LookupMode::GoogleFirst)
                && state.config.book_verification_cache_ttl.is_some()
            {
                crate::books::verifications::find(&state.pool, &verification_key(state, source, proposal))
                    .await.unwrap_or_else(|error| {
                        tracing::warn!(class = %crate::error::db_error_class(&error), "shared book verification read failed");
                        None
                    })
            } else {
                None
            };
            (index, false, found)
        });
    }
    let hits = stream::iter(reads)
        .buffer_unordered(SEARCH_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
    cached.resize_with(proposals.len(), || None);
    for (index, durable, hit) in hits {
        cached[index] = hit;
        if durable {
            known.insert(index);
        }
    }
    // Never turn an embedding suggestion into a network request. Recheck
    // the same durable identity, and keep all independently proposed works.
    if lookup != LookupMode::CrossCheck && proposals.len() < MAX_RECOMMENDATIONS {
        for suggested in suggested {
            if proposals.iter().any(|p| {
                title_matches(&p.title, &suggested.title)
                    && author_matches(&p.author, &suggested.author)
            }) || local
                .iter()
                .flat_map(|c| &c.editions)
                .any(|e| matches_published_name(e, &suggested))
            {
                continue;
            }
            let Ok(Some(hit)) =
                super::knowledge::find(&state.pool, &source.language, &suggested).await
            else {
                continue;
            };
            let keys = crate::books::verifications::edition_keys(&hit.editions);
            if cached.iter().flatten().any(|c| {
                crate::books::verifications::edition_keys(&c.editions)
                    .iter()
                    .any(|k| keys.contains(k))
            }) {
                continue;
            }
            trace::record(
                "external_embedding_candidate",
                json!({"proposal_index":proposals.len()}),
            );
            known.insert(proposals.len());
            cached.push(Some(hit));
            proposals.push(suggested);
            break;
        }
    }
    drop(cache);
    let mut failed_sources = HashSet::new();
    trace::register_proposals(proposals.len());
    let mut google = vec![None; proposals.len()];
    let mut sufficient = vec![false; proposals.len()];
    let mut indices = Vec::new();
    let mut missing = Vec::new();
    let mut pages = Vec::new();
    let precheck = matches!(lookup, LookupMode::GoogleFirst | LookupMode::CrossCheck)
        && state.book_web_search.is_some()
        && state.book_source.google_available();
    // One concurrency slot per proposal through both providers. Preserve the
    // original order for the single batched identity check, even on a slow first hit.
    let mut jobs = Vec::new();
    for (index, proposal) in proposals.iter().enumerate() {
        if cached[index].is_some() {
            continue;
        }
        let query = proposal.query()?;
        jobs.push(trace::PROPOSAL_INDEX.scope(index,async move {
            let batch = if precheck && !proposal.translation_lookup {
                trace::record("google_precheck", json!({"proposal_index":index}));
                let probe = timeout(std::time::Duration::from_secs(10), async {
                    if lookup == LookupMode::CrossCheck {
                        state
                            .book_source
                            .search_recommendations(RecommendationSource::GoogleBooks, &query)
                            .await
                            .map(GoogleBatch::complete)
                    } else {
                        google_candidates(state, &query, proposal, &source.language, local).await
                    }
                })
                .await;
                let Ok(Ok(batch)) = probe else {
                    trace::record("source_error", json!({"provider":"Google Books","proposal_index":index,"class":if probe.is_err(){"timeout"}else{"provider_failure"}}));
                    return (index, Err(()));
                };
                let skip_web = lookup == LookupMode::GoogleFirst && batch.books.iter().any(|e| {
                    proposal.matches(&e.book) && e.book.language.as_deref().is_some_and(|l| language_matches(l, &source.language))
                });
                trace::record("google_precheck_result", json!({"proposal_index":index,"count":batch.books.len(),"skip_web":skip_web}));
                if skip_web {
                    return (index, Ok((Some(batch), None)));
                }
                Some(batch)
            } else {
                None
            };
            let result = match &state.book_web_search {
                Some(search) => super::verification::search_one(search.as_ref(), source, proposal, "Brave").await,
                None => Ok(Vec::new()),
            };
            (index, Ok((batch, Some(result))))
        }));
    }
    // Do not leave a worker idle behind a slow first proposal. Restore the
    // original order before assigning verification IDs.
    let mut probes = stream::iter(jobs)
        .buffer_unordered(SEARCH_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
    probes.sort_by_key(|(index, _)| *index);
    for (index, probe) in probes {
        let Ok((batch, web)) = probe else {
            failed_sources.insert(index);
            continue;
        };
        google[index] = batch;
        if let Some(result) = web {
            indices.push(index);
            missing.push(proposals[index].clone());
            pages.push(result);
        } else {
            sufficient[index] = true;
        }
    }
    let mut fresh =
        match super::verification::resolve(state, source, &missing, &indices, pages).await {
            Ok(outcomes) => outcomes.into_iter(),
            Err(code) => {
                trace::record("web_verification_fallback", json!({"reason":code}));
                let status = if code == SOURCE_FAILED {
                    crate::books::verifications::Status::SourceFailed
                } else {
                    crate::books::verifications::Status::Unconfirmed
                };
                missing
                    .iter()
                    .cloned()
                    .map(|proposal| super::verification::Outcome {
                        status,
                        resolution: Some(super::verification::Resolution::original(proposal)),
                    })
                    .collect::<Vec<_>>()
                    .into_iter()
            }
        };
    let mut resolved = Vec::new();
    for (index, hit) in cached.iter_mut().enumerate() {
        let resolution = match hit {
            Some(identity) => {
                if !known.contains(&index) {
                    trace::record("shared_verification_hit", json!({"proposal_index":index}));
                }
                Some(super::verification::Resolution::from_shared(&identity.name))
            }
            // A failed Google-first probe has no web result to consume. Let
            // Open Library check the original safe proposal, not a guessed alias.
            None if failed_sources.contains(&index) && lookup == LookupMode::GoogleFirst => Some(
                super::verification::Resolution::original(proposals[index].clone()),
            ),
            None if failed_sources.contains(&index) => None,
            None if sufficient[index] => Some(super::verification::Resolution::original(
                proposals[index].clone(),
            )),
            None => {
                let outcome = fresh.next().expect("one resolution per proposal");
                save_verification(
                    state,
                    source,
                    &proposals[index],
                    outcome.status,
                    outcome.resolution.as_ref(),
                    &[],
                )
                .await;
                if matches!(lookup, LookupMode::Fallback | LookupMode::GoogleFirst)
                    && outcome.resolution.is_none()
                    && matches!(
                        outcome.status,
                        crate::books::verifications::Status::Unconfirmed
                    )
                {
                    trace::record("original_name_retry", json!({"proposal_index":index}));
                    Some(super::verification::Resolution::original(
                        proposals[index].clone(),
                    ))
                } else {
                    outcome.resolution
                }
            }
        };
        if proposals[index].translation_lookup
            && hit.is_none()
            && resolution.as_ref().is_none_or(|r| {
                r.evidence.is_none() || title_matches(&proposals[index].title, &r.proposal.title)
            })
        {
            resolved.push(None);
            continue;
        }
        // Web verification can turn a misspelled proposal into a known edition.
        // Keep the current evidence and recheck the ISBN before skipping providers.
        if hit.is_none()
            && lookup != LookupMode::CrossCheck
            && let Some(verified) = &resolution
            && verified.evidence.is_some()
            && (verified.has_isbn() || verified.proposal.query()? != proposals[index].query()?)
        {
            match super::knowledge::find(&state.pool, &source.language, &verified.proposal).await {
                Ok(Some(mut identity)) => {
                    identity
                        .editions
                        .retain(|e| verified.plausible(&e.book, &proposals[index]));
                    if !identity.editions.is_empty() {
                        trace::record(
                            "external_knowledge_hit",
                            json!({"proposal_index":index,"after_verification":true}),
                        );
                        *hit = Some(identity);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(class=%crate::error::db_error_class(&error),"verified book knowledge read failed")
                }
            }
        }
        resolved.push(resolution);
    }
    let mut accepted = HashSet::new();
    let mut external_results: Vec<(usize, Recommendation)> = Vec::new();
    // Preserve per-proposal Google-first semantics, but assess each source's candidates
    // together. A confirmed identity can still be irrelevant to this discussion.
    // Keep Google continuation independent of the cross-provider fallback.
    let mut confirmed_google = HashSet::new();
    let mut pending = vec![None; proposals.len()];
    // Reuse the existing second Google selection batch for title variants.
    // When the other proposals alone cannot reach the target, there is
    // no benefit to splitting off another model round for a miss.
    let stage_variants = nominated_count > GOOGLE_NATIVE_TARGET;
    let mut searches: Vec<_> = google
        .into_iter()
        .map(|batch| GoogleSearch {
            prefetched: batch,
            deferred: Vec::new(),
            budget: std::time::Duration::from_secs(10),
        })
        .collect();
    let mut carried = Vec::new();
    for (provider, category, provider_name, resume) in [
        (
            RecommendationSource::GoogleBooks,
            RecommendationCategory::GoogleBooks,
            "Google Books",
            false,
        ),
        (
            RecommendationSource::GoogleBooks,
            RecommendationCategory::GoogleBooks,
            "Google Books",
            true,
        ),
        (
            RecommendationSource::OpenLibrary,
            RecommendationCategory::OpenLibrary,
            "Open Library",
            false,
        ),
    ] {
        let mut jobs = Vec::new();
        let mut review = std::mem::take(&mut carried);
        let ol_deadline = supplemental_deadline(
            provider,
            !external_results.is_empty() || catalog_picked.load(Ordering::Relaxed),
            state.book_source.google_available() && failed_sources.len() < proposals.len(),
        );
        // Never count raw hits, duplicate editions, low relevance or English
        // alternatives for a Spanish/Chinese discussion toward this threshold.
        let skip_fallback = (resume || provider == RecommendationSource::OpenLibrary)
            && enough_google_books(&external_results, &source.language);
        for (index, (proposal, search)) in proposals.iter().zip(&mut searches).enumerate() {
            let GoogleSearch {
                prefetched,
                deferred,
                budget,
            } = search;
            if accepted.contains(&index)
                || (provider == RecommendationSource::GoogleBooks
                    && failed_sources.contains(&index))
            {
                continue;
            }
            if resume && skip_fallback && (!deferred.is_empty() || pending[index].is_some()) {
                trace::record(
                    "google_continuation_skipped",
                    json!({"proposal_index":index, "reason":"enough_google_books"}),
                );
            }
            if resume && (skip_fallback || confirmed_google.contains(&index)) {
                continue;
            }
            if provider == RecommendationSource::OpenLibrary && confirmed_google.contains(&index) {
                trace::record(
                    "open_library_skipped",
                    json!({"proposal_index":index,"reason":"google_identity_confirmed"}),
                );
                continue;
            }
            if skip_fallback && cached[index].is_none() {
                trace::record(
                    "open_library_skipped",
                    json!({"proposal_index":index,"reason":"enough_google_books"}),
                );
                continue;
            }
            let Some(resolution) = &resolved[index] else {
                continue;
            };
            let mut remaining = pending[index].take();
            if resume && remaining.is_none() && deferred.is_empty() {
                continue;
            }
            let cached_entry = cached[index].as_ref();
            jobs.push(trace::PROPOSAL_INDEX.scope(index,async move {
                let started = std::time::Instant::now();
                let batch = if let Some(identity) = cached_entry {
                    if identity
                        .editions
                        .first()
                        .is_none_or(|e| e.book.source != provider_name)
                    {
                        return Ok(None);
                    }
                    GoogleBatch::complete(identity.editions.clone())
                } else {
                    let is_google = provider == RecommendationSource::GoogleBooks;
                    let google_enabled = state.book_source.google_available();
                    if is_google && !google_enabled {
                        return Ok(None);
                    }
                    let mut batch = GoogleBatch::complete(Vec::new());
                    // A corrected name may already match the initial details.
                    // ISBN lookups still require matching search metadata.
                    let probe_only = is_google && prefetched.as_ref().is_some_and(|probe| {
                        lookup == LookupMode::CrossCheck || (!resolution.has_isbn()
                            && has_native_match(probe, &resolution.proposal, &source.language, local,false))
                    });
                    let mut queries = if resume {
                        let mut rest = std::mem::take(deferred);
                        if remaining.is_some() {
                            rest.insert(0, proposal.query()?);
                        }
                        rest
                    } else if probe_only {
                        vec![proposal.query()?]
                    } else if is_google || !google_enabled {
                        let target=if proposal.translation_lookup {&resolution.proposal}else{proposal};
                        lookup_queries(resolution, target,is_google)?
                    } else {
                        vec![resolution.query()?]
                    };
                    if is_google && !resume && stage_variants && queries.len() > 1 {
                        *deferred = queries.split_off(1);
                    }
                    let deadline = ol_deadline.unwrap_or_else(|| tokio::time::Instant::now() +
                        if is_google { *budget } else { Duration::from_secs(10) });
                    if ol_deadline.is_some() && tokio::time::Instant::now() >= deadline {
                        trace::record("open_library_skipped", json!({"proposal_index":index,"reason":"supplemental_budget"}));
                        return Ok(None);
                    }
                    for (variant, query) in queries.into_iter().enumerate() {
                        if is_google && remaining.is_none() && prefetched.is_some() && google_query_key(&query) == google_query_key(&proposal.query()?) {
                            batch = prefetched.take().expect("prefetched Google candidates");
                        } else {
                            trace::record(
                                "source_query",
                                json!({"provider":provider_name,"proposal_index":index,"query":query,"variant":variant,"continuation":resume}),
                            );
                            batch = match tokio::time::timeout_at(
                                deadline,
                                async {
                                    if let Some(tail) = remaining.take() {
                                        state.book_source.remaining_google_details(tail).await.map(GoogleBatch::complete)
                                    } else if is_google {
                                        let original=proposal.original_work();
                                        let expected=original.as_ref().filter(|o| o.query().as_deref()==Ok(query.as_str())).unwrap_or(&resolution.proposal);
                                        google_candidates(state, &query, expected, &source.language, local).await
                                    } else {
                                        state.book_source.search_recommendations(provider, &query).await.map(GoogleBatch::complete)
                                    }
                                },
                            )
                            .await
                            {
                                Ok(Ok(books)) => books,
                                Err(_) if ol_deadline.is_some() => {
                                    trace::record("open_library_skipped", json!({"proposal_index":index,"reason":"supplemental_budget"}));
                                    return Ok(None);
                                }
                                failed => {
                                    let class = if failed.is_err() {
                                        "timeout"
                                    } else {
                                        "provider_failure"
                                    };
                                    trace::record(
                                        "source_error",
                                        json!({"provider":provider_name,"class":class,"duration_ms":started.elapsed().as_millis()}),
                                    );
                                    save_verification(
                                        state,
                                        source,
                                        proposal,
                                        crate::books::verifications::Status::SourceFailed,
                                        Some(resolution),
                                        &[],
                                    )
                                    .await;
                                    return Ok(Some((index,started.elapsed(),None)));
                                }
                            };
                        }
                        if batch.books.iter().any(|e| {
                            e.book.source == provider_name
                                && !e.book.source_id.trim().is_empty()
                                && resolution.plausible(&e.book, proposal)
                                && e.book
                                    .language
                                    .as_deref()
                                    .is_some_and(|l| language_matches(l, &source.language))
                        }) {
                            deferred.clear();
                            break;
                        }
                    }
                    *budget = deadline.saturating_duration_since(tokio::time::Instant::now());
                    batch
                };
                Ok::<_, &'static str>(Some((index, started.elapsed(), Some(batch))))
            }));
        }
        let mut outcomes = stream::iter(jobs)
            .buffer_unordered(SEARCH_CONCURRENCY)
            .try_collect::<Vec<_>>()
            .await?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        outcomes.sort_by_key(|(index, _, _)| *index);
        for (index, duration, books) in outcomes {
            let Some(batch) = books else {
                failed_sources.insert(index);
                continue;
            };
            let proposal = &proposals[index];
            pending[index] = batch.tail;
            let books = batch.books;
            let resolution = resolved[index].as_ref().ok_or(INVALID_OUTPUT)?;
            if trace::enabled() {
                trace::record(
                    "source_result",
                    json!({"provider":provider_name,"proposal_index":index,"cached":cached[index].is_some(),"duration_ms":duration.as_millis(),"candidates":books.iter().map(|e|json!({"title":e.book.title,"authors":e.book.authors,"language":e.book.language,"source_id":e.book.source_id,"identity_match":resolution.matches(&e.book),"identity_review":!resolution.matches(&e.book) && resolution.plausible(&e.book,proposal),"language_allowed":e.book.language.as_deref().is_some_and(|l|language_matches(l,&source.language))})).collect::<Vec<_>>()}),
                );
            }
            let books = books
                .into_iter()
                .filter(|edition| resolution.plausible(&edition.book, proposal))
                .collect();
            for mut candidate in external_candidates(books, category, local, &source.language) {
                if external_results
                    .iter()
                    .any(|(_, book)| shares_edition(&candidate.editions, &book.editions))
                {
                    accepted.insert(index);
                    continue;
                }
                candidate.identity_review = candidate
                    .source_editions
                    .iter()
                    .any(|e| !resolution.matches(&e.book));
                if proposal.translation_lookup
                    && (!candidate.editions[0].is_native(&source.language)
                        || teacher_translation(proposal, &candidate, local).is_none())
                {
                    continue;
                }
                candidate.proposal = Some(proposal.clone());
                candidate.verification = resolution.evidence.clone();
                // Only matched ISBNs can lack authors here. Keep the API response
                // unchanged in source_editions so shared hits retain provenance.
                if let Some(author) = resolution.verified_author() {
                    for edition in &mut candidate.editions {
                        if edition
                            .authors
                            .as_deref()
                            .is_none_or(|a| a.trim().is_empty())
                        {
                            edition.authors = Some(author.to_owned());
                        }
                    }
                }
                review.push((index, candidate));
            }
        }
        if review.is_empty() {
            continue;
        }
        // One possible native pick cannot stop the next search. Review it
        // alongside those hits, unless its own remaining IDs need a verdict.
        if provider == RecommendationSource::GoogleBooks
            && !resume
            && searches.iter().any(|search| !search.deferred.is_empty())
            && review.iter().all(|(index, _)| pending[*index].is_none())
            && review
                .iter()
                .filter(|(owner, c)| {
                    *owner < nominated_count && has_native_edition(&c.editions, &source.language)
                })
                .map(|(owner, _)| *owner)
                .collect::<HashSet<_>>()
                .len()
                < GOOGLE_NATIVE_TARGET
        {
            trace::record("google_review_deferred", json!({"candidates":review.len()}));
            carried = review;
            continue;
        }
        review.sort_by_key(|(index, _)| *index);
        let (owners, candidates): (Vec<_>, Vec<_>) = review.into_iter().unzip();
        let evaluation = trace::stage("external_selection");
        let (additional, unexpected, verified) =
            choose(state, source, turns, &candidates, true).await?;
        drop(evaluation);
        if unexpected.error.is_some() || !unexpected.proposals.is_empty() {
            return Err(INVALID_OUTPUT);
        }
        for selected in verified {
            let owner = owners[selected];
            if provider == RecommendationSource::GoogleBooks {
                confirmed_google.insert(owner);
            }
            if !known.contains(&owner)
                && let Some(resolution) = resolved[owner].as_ref()
                && !(lookup == LookupMode::BraveFirst
                    && state.book_web_search.is_some()
                    && resolution.evidence.is_none())
                && let Err(error) = super::knowledge::remember(
                    &state.pool,
                    &source.language,
                    &proposals[owner],
                    resolution,
                    &candidates[selected].source_editions,
                )
                .await
            {
                tracing::warn!(class=%crate::error::db_error_class(&error),"external book knowledge write failed");
            }
            if let Some(digests) = &state.config.book_digests {
                digests.schedule_external(&state.pool, &candidates[selected].source_editions);
            }
            if cached[owner].is_none() {
                save_verification(
                    state,
                    source,
                    &proposals[owner],
                    crate::books::verifications::Status::Confirmed,
                    resolved[owner].as_ref(),
                    &candidates[selected].source_editions,
                )
                .await;
            }
        }
        for mut book in additional {
            let selected = candidates
                .iter()
                .position(|candidate| shares_edition(&candidate.editions, &book.editions))
                .ok_or(INVALID_OUTPUT)?;
            let owner = owners[selected];
            if book.model_confirmed_translation
                && has_native_edition(&book.editions, &source.language)
            {
                let candidate = &candidates[selected];
                book.translated_from = attested_original(&proposals[owner], candidate);
                if let Some(original) = &book.translated_from
                    && !proposals[owner].translation_lookup
                    && let Some(resolution) = resolved[owner].as_ref()
                    && !(lookup == LookupMode::BraveFirst
                        && state.book_web_search.is_some()
                        && resolution.evidence.is_none())
                    && let Some(edition) = displayed_edition(candidate)
                    && resolution.matches(&edition.book)
                    && let Err(error) = super::knowledge::remember_translation(
                        &state.pool,
                        &source.language,
                        original,
                        resolution,
                        edition,
                    )
                    .await
                {
                    tracing::warn!(class=%crate::error::db_error_class(&error),"translation knowledge write failed");
                }
                book.translated_work =
                    teacher_translation(&proposals[owner], &candidates[selected], local);
            }
            if book.translated_work.is_some() {
                trace::record(
                    "teacher_translation",
                    json!({"proposal_index":owner,"bonus":5}),
                );
            }
            accepted.insert(owner);
            if !external_results
                .iter()
                .any(|(_, other)| shares_edition(&book.editions, &other.editions))
            {
                external_results.push((owner, book));
            }
        }
    }
    drop(external_lookup);
    external_results.sort_by_key(|(index, _)| *index);
    Ok((
        external_results.into_iter().map(|(_, book)| book).collect(),
        nominations
            .error
            .or((!failed_sources.is_empty()).then_some(SOURCE_FAILED)),
    ))
}

pub(super) async fn generate(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &mut Vec<Candidate>,
) -> Result<Vec<Recommendation>, &'static str> {
    let mode = state.config.book_proposal_mode;
    let lookup = state.config.book_lookup_mode;
    trace::record(
        "external_modes",
        json!({"proposal":format!("{mode:?}"),"lookup":format!("{lookup:?}")}),
    );
    // Both branches need the same shortlist, but independent nominations only need
    // the dialogue. Share one in-task future so either branch can finish filtering.
    let shortlist = async move {
        let _filter = trace::stage("embedding_filter");
        let suggested = super::embedding::filter(state, source, turns, candidates).await;
        (candidates.as_slice(), suggested)
    }
    .shared();
    let catalog_picked = AtomicBool::new(false);
    let catalog = async {
        let (local, _) = shortlist.clone().await;
        // Combined mode still needs this call to nominate external works.
        if mode.separate() && local.is_empty() {
            trace::record("catalog_skipped", json!({"reason":"empty_catalog"}));
            return Ok((Vec::new(), Nominations::default(), Vec::new()));
        }
        let _catalog = trace::stage("catalog_selection");
        let result = choose(state, source, turns, local, false).await?;
        catalog_picked.store(!result.0.is_empty(), Ordering::Relaxed);
        Ok::<_, &'static str>(result)
    };
    // A failed nomination or lookup only matters when no book was selected at all.
    // Keep both futures in this task so cancellation, usage tracking and
    // provider caches stay scoped to the same generation.
    let (mut results, (external, failure)) = if mode == ProposalMode::Parallel {
        let lookup = async {
            let nominations = independent_proposals(state, source, turns).await;
            external_books(
                state,
                source,
                turns,
                shortlist.clone().await,
                nominations,
                &catalog_picked,
            )
            .await
        };
        let ((books, _, _), external) = tokio::try_join!(catalog, lookup)?;
        (books, external)
    } else {
        let (books, mut nominations, _) = catalog.await?;
        if mode.separate() {
            nominations = independent_proposals(state, source, turns).await;
        }
        (
            books,
            external_books(
                state,
                source,
                turns,
                shortlist.await,
                nominations,
                &catalog_picked,
            )
            .await?,
        )
    };
    if results.is_empty()
        && external.is_empty()
        && let Some(code) = failure
    {
        return Err(code);
    }
    results.extend(external);
    let mut books = finalize(results, &source.language);
    if !books.is_empty() {
        // Batch-local IDs can collide and ranking changes their order. Resolve
        // content requests from the retained books, using final IDs only.
        let mut candidates = writing_candidates(&books);
        let indices: Vec<_> = books
            .iter()
            .enumerate()
            .filter_map(|(id, book)| book.needs_content.then_some(id))
            .collect();
        if !indices.is_empty() {
            let _supplement = trace::stage("content_supplement");
            trace::record(
                "content_supplement_request",
                json!({"phase":"writing","candidate_ids":indices}),
            );
            let added =
                super::content::supplement(state, &source.language, &mut candidates, &indices)
                    .await;
            trace::record("content_supplement_done", json!({"added":added}));
        }
        let _writing = trace::stage("writing");
        let req = writing_request(&json!(discussion(source, turns)), &candidates)?;
        record_sizes(&req.input);
        trace::record(
            "ai_request",
            json!({"phase":"writing","candidate_count":books.len(),"dialogue_included":true,"input_bytes":req.input.to_string().len()}),
        );
        apply_writing(&mut books, complete(state, source, req).await?)?;
    }
    Ok(books)
}

fn verification_key<'a>(
    state: &AppState,
    source: &'a Source,
    proposal: &'a Proposal,
) -> crate::books::verifications::Key<'a> {
    crate::books::verifications::Key {
        title: &proposal.title,
        author: &proposal.author,
        language: &source.language,
        rules_version: if proposal.translation_lookup {
            "book-recommendations-v29-translation"
        } else if state.config.book_lookup_mode == LookupMode::GoogleFirst
            && state.book_web_search.is_some()
        {
            "book-recommendations-v27-google-first"
        } else {
            super::RULES_VERSION
        },
        web_verified: state.book_web_search.is_some()
            && state.config.book_lookup_mode == LookupMode::BraveFirst,
    }
}

async fn save_verification(
    state: &AppState,
    source: &Source,
    proposal: &Proposal,
    status: crate::books::verifications::Status,
    resolution: Option<&super::verification::Resolution>,
    editions: &[RecommendationEdition],
) {
    if !matches!(
        state.config.book_lookup_mode,
        LookupMode::BraveFirst | LookupMode::GoogleFirst
    ) {
        return;
    }
    let Some(ttl) = state.config.book_verification_cache_ttl else {
        return;
    };
    // A successful API lookup after bypassing Brave must not become a reusable
    // web-verified identity. Keep the incomplete status so a later run retries.
    let web_bypassed =
        state.book_web_search.is_some() && resolution.is_some_and(|value| value.evidence.is_none());
    if web_bypassed
        && state.config.book_lookup_mode == LookupMode::BraveFirst
        && matches!(status, crate::books::verifications::Status::Confirmed)
    {
        return;
    }
    let name = resolution
        .filter(|_| !web_bypassed || state.config.book_lookup_mode == LookupMode::GoogleFirst)
        .map(super::verification::Resolution::shared_name);
    if let Err(error) = crate::books::verifications::record(
        &state.pool,
        &verification_key(state, source, proposal),
        status,
        name.as_ref(),
        editions,
        ttl,
    )
    .await
    {
        tracing::warn!(class = %crate::error::db_error_class(&error), "shared book verification write failed");
    }
}

#[cfg(test)]
#[path = "evaluation.rs"]
mod evaluation;
