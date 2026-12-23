use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;
use uuid::Uuid;

use crate::{
    AppState,
    ai::{AiError, ChatRole, ChatTurn, StructuredRequest},
    books::sources::{RecommendationEdition, RecommendationSource, isbn13},
    books::store::BookWork,
    observability::diagnostics::AiActivity,
};

use super::store::Source;
use super::{Edition, Recommendation, RecommendationCategory};
use super::{LookupMode, ProposalMode, trace};

pub(super) const MAX_RECOMMENDATIONS: usize = 5;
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
            work_id: Some(work.id),
            category: RecommendationCategory::TeacherList,
            teacher_recommended,
            editions: if work.is_active {
                work.editions
                    .into_iter()
                    .filter(|edition| edition.is_active)
                    .map(Edition::from)
                    .collect()
            } else {
                Vec::new()
            },
        };
        candidate
            .editions
            .retain(|edition| edition.matches(language));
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
    // Apply language preference to the complete relevant selection, before the five-work
    // limit: neither teacher priority nor English external books may displace native books.
    if books
        .iter()
        .any(|book| has_native_edition(&book.editions, language))
    {
        books.retain(|book| has_native_edition(&book.editions, language));
        for book in &mut books {
            prefer_native_editions(&mut book.editions, language);
        }
    }
    // Stable sort preserves the model order when both scores tie.
    books.sort_by_key(|book| {
        let bonus = if book.teacher_recommended {
            5
        } else if matches!(book.source, RecommendationCategory::TeacherList) {
            2
        } else {
            0
        };
        std::cmp::Reverse((book.score + bonus, book.score))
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

fn external_candidates(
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    score: u8,
    id: String,
    reason: String,
    question: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choices {
    picks: Vec<Pick>,
    proposals: Vec<Proposal>,
    #[serde(default)]
    content_requests: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    pub(super) title: String,
    pub(super) author: String,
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

pub(super) fn title_matches(proposed: &str, actual: &str) -> bool {
    fn parts(value: &str, from_api: bool) -> (String, Option<String>) {
        let title = edition_title(value, from_api);
        title.split_once([':', '：']).map_or_else(
            || (book_key(title), None),
            |(main, sub)| (book_key(main), Some(book_key(sub))),
        )
    }
    let (left, a) = parts(proposed, false);
    let (right, b) = parts(actual, true);
    !left.is_empty() && left == right && (a.is_none() || b.is_none() || a == b)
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

fn author_matches(proposed: &str, actual: &str) -> bool {
    let expected = authors(proposed);
    let found = authors(actual);
    !expected.is_empty() && expected.iter().all(|name| found.contains(name))
}

// An abbreviated surname is only a hint for the joint identity/relevance review.
// Never match arbitrary substrings or treat a translator as an author.
pub(super) fn abbreviated_author(proposed: &str, actual: &str) -> bool {
    if proposed.contains([',', '，', ';', '；', '、', '/', '／', '|', '｜']) {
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
fn lookup_queries(
    resolution: &super::verification::Resolution,
    original: &Proposal,
) -> Result<Vec<String>, &'static str> {
    let mut queries = vec![resolution.query()?];
    if resolution.has_isbn() {
        return Ok(queries);
    }
    let original_query = original.query()?;
    if queries[0] != original_query {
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
        if !queries.contains(&query) {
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

    pub(super) fn query(&self) -> Result<String, &'static str> {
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
            json!({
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
                "web_content": candidate.web_content.iter().take(if content_limit == 0 { 0 } else { (content_limit / 1200).clamp(1, 5) }).map(|page| json!({
                    "title":page.title,"url":page.url,"snippet":excerpt(&page.snippet,content_limit)
                })).collect::<Vec<_>>(),
            })
        })
        .collect()
}

fn make_request(
    source: &Source,
    turns: &[ChatTurn],
    candidates: &[Candidate],
    phase: Phase,
    mode: ProposalMode,
) -> Result<StructuredRequest, &'static str> {
    let dialogue = turns.iter().map(|turn| json!({
        "role": match turn.role { ChatRole::User => "student", ChatRole::Assistant => "assistant" },
        "content": turn.content
    })).collect::<Vec<_>>();
    let context = Context {
        topic: &source.title,
        guiding_questions: &source.guiding_questions,
        language: &source.language,
        summary: json!({"stance":source.stance, "reasons":source.reasons,"claim":source.claim}),
        dialogue: Some(json!(dialogue)),
    };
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
    for limit in [16000, 8000, 4000, 2000, 1000, 500, 250, 128, 0] {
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
        system: PROMPT.replace(
            "{{PROPOSAL_RULE}}",
            mode.instruction(phase == Phase::Proposals),
        ),
        input,
        schema: json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "picks": { "type": "array", "items": {
                    "type": "object", "additionalProperties": false,
                    "properties": { "id": {"type":"string"}, "score":{"type":"integer","minimum":0,"maximum":100}, "reason": {"type":"string"}, "question": {"type":"string"} },
                    "required":["id","score","reason","question"]
                }},
                "content_requests": {"type":"array","maxItems":5,"items":{"type":"string"}},
                "proposals": { "type": "array", "items": {
                    "type": "object", "additionalProperties": false,
                    "properties": {"title": {"type":"string"}, "author": {"type":"string"}},
                    "required": ["title", "author"]
                }}
            },
            "required":["picks","proposals","content_requests"]
        }),
    })
}

fn materialize(
    choices: Choices,
    candidates: &[Candidate],
) -> Result<(Vec<Recommendation>, Vec<Proposal>), &'static str> {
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
        let (reason, question) = (pick.reason.trim(), pick.question.trim());
        if reason.is_empty()
            || question.is_empty()
            || reason.chars().count() > 1000
            || question.chars().count() > 500
            || !selected.insert(index)
        {
            continue;
        }
        let candidate = &candidates[index];
        results.push(Recommendation {
            score: pick.score,
            work_id: candidate.work_id,
            source: candidate.category,
            teacher_recommended: candidate.teacher_recommended,
            editions: candidate.editions.clone(),
            reason: reason.to_string(),
            question: question.to_string(),
        });
    }
    if has_picks && results.is_empty() {
        return Err(INVALID_OUTPUT);
    }
    results.retain(|book| book.score >= 60);
    if choices.proposals.len() > MAX_RECOMMENDATIONS {
        return Err(INVALID_OUTPUT);
    }
    for proposal in &choices.proposals {
        proposal.query()?;
    }
    Ok((results, choices.proposals))
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Catalog,
    External,
    Proposals,
}

async fn complete_choices(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &[Candidate],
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
    req.input["content_search_available"] =
        json!(state.book_web_search.is_some() && phase != Phase::Proposals);
    req.input["content_search_complete"] = json!(content_complete);
    let started = std::time::Instant::now();
    if trace::enabled() {
        trace::record(
            "ai_request",
            json!({"phase":req.input["phase"],"language":source.language,
                "content_search_complete":content_complete,"content_search_available":req.input["content_search_available"],
                "dialogue_included":!req.input["context"]["dialogue"].is_null(),"candidates":candidates.iter().enumerate().map(|(id,c)|json!({"id":id,"teacher_recommended":c.teacher_recommended,"proposal":c.proposal,"editions":c.editions.iter().map(trace::edition).collect::<Vec<_>>()})).collect::<Vec<_>>()}),
        );
    }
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
    let choices: Choices = activity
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

async fn choose(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &[Candidate],
    external: bool,
) -> Result<(Vec<Recommendation>, Vec<Proposal>), &'static str> {
    let mut candidates = candidates.to_vec();
    super::content::load(&state.pool, &source.language, &mut candidates).await;
    if !external && let Some(digests) = &state.config.book_digests {
        digests.load(&state.pool, &mut candidates).await;
    }
    let phase = if external {
        Phase::External
    } else {
        Phase::Catalog
    };
    let mut choices = complete_choices(state, source, turns, &candidates, phase, false).await?;
    if choices.content_requests.len() > MAX_RECOMMENDATIONS {
        return Err(INVALID_OUTPUT);
    }
    let indices: Vec<_> = choices
        .content_requests
        .iter()
        .map(|id| {
            id.parse::<usize>()
                .ok()
                .filter(|index| index.to_string() == *id && *index < candidates.len())
                .ok_or(INVALID_OUTPUT)
        })
        .collect::<Result<_, _>>()?;
    if !indices.is_empty() {
        trace::record(
            "content_supplement_request",
            json!({
                "phase":if external {"external"} else {"catalog"},"candidate_ids":indices
            }),
        );
        super::content::supplement(state, &source.language, &mut candidates, &indices).await;
        choices = complete_choices(state, source, turns, &candidates, phase, true).await?;
        if !choices.content_requests.is_empty() {
            return Err(INVALID_OUTPUT);
        }
    }
    if !external && state.config.book_proposal_mode.separate() {
        choices.proposals.clear();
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
    let raw_pick_count = choices.picks.len();
    let result = materialize(choices, &candidates)
        .inspect_err(|code| trace::record("ai_error", json!({"class":code})))?;
    if trace::enabled() {
        trace::record(
            "ai_selection",
            json!({"picked_ids":picked_ids,"raw_pick_count":raw_pick_count,"accepted_count":result.0.len(),"proposals":result.1,"books":trace::books(&result.0)}),
        );
    }
    Ok(result)
}

pub(super) async fn generate(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    local: &[Candidate],
) -> Result<Vec<Recommendation>, &'static str> {
    let mode = state.config.book_proposal_mode;
    let lookup = state.config.book_lookup_mode;
    trace::record(
        "external_modes",
        json!({"proposal":format!("{mode:?}"),"lookup":format!("{lookup:?}")}),
    );
    let (mut results, mut proposals) = choose(state, source, turns, local, false).await?;
    if mode.separate() {
        let extra = complete_choices(state, source, turns, &[], Phase::Proposals, true).await?;
        if !extra.content_requests.is_empty() || !extra.picks.is_empty() {
            return Err(INVALID_OUTPUT);
        }
        proposals = materialize(extra, &[])?.1;
        trace::record("independent_proposals", json!({"proposals":proposals}));
    }
    let mut searched = HashSet::new();
    let proposals: Vec<_> = proposals
        .into_iter()
        .filter(|proposal| searched.insert(proposal.query().expect("validated proposal")))
        .collect();
    let mut cached = Vec::new();
    let mut known = HashSet::new();
    for (index, proposal) in proposals.iter().enumerate() {
        match super::knowledge::find(&state.pool, &source.language, proposal).await {
            Ok(Some(identity)) => {
                trace::record("external_knowledge_hit", json!({"proposal_index":index}));
                known.insert(index);
                cached.push(Some(identity));
                continue;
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
        cached.push(found);
    }
    let mut failed_sources = HashSet::new();
    let mut google = vec![None; proposals.len()];
    let mut sufficient = vec![false; proposals.len()];
    if matches!(lookup, LookupMode::GoogleFirst | LookupMode::CrossCheck)
        && state.book_web_search.is_some()
        && state.book_source.google_available()
    {
        for (index, proposal) in proposals.iter().enumerate() {
            if cached[index].is_some() {
                continue;
            }
            let query = proposal.query()?;
            trace::record("google_precheck", json!({"proposal_index":index}));
            let probe = timeout(
                std::time::Duration::from_secs(10),
                state
                    .book_source
                    .search_recommendations(RecommendationSource::GoogleBooks, &query),
            )
            .await;
            let Ok(Ok(books)) = probe else {
                failed_sources.insert(index);
                trace::record(
                    "source_error",
                    json!({"provider":"Google Books","proposal_index":index,"class":if probe.is_err(){"timeout"}else{"provider_failure"}}),
                );
                continue;
            };
            sufficient[index] = lookup == LookupMode::GoogleFirst
                && books.iter().any(|e| {
                    proposal.matches(&e.book)
                        && e.book
                            .language
                            .as_deref()
                            .is_some_and(|l| language_matches(l, &source.language))
                });
            trace::record(
                "google_precheck_result",
                json!({"proposal_index":index,"count":books.len(),"skip_web":sufficient[index]}),
            );
            google[index] = Some(books);
        }
    }
    let (indices, missing): (Vec<_>, Vec<_>) = proposals
        .iter()
        .zip(&cached)
        .enumerate()
        .filter(|(i, (_, hit))| hit.is_none() && !sufficient[*i] && !failed_sources.contains(i))
        .map(|(i, (p, _))| (i, p.clone()))
        .unzip();
    let mut fresh = match super::verification::resolve(state, source, &missing, &indices).await {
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
    for (index, hit) in cached.iter().enumerate() {
        let resolution = match hit {
            Some(identity) => {
                if !known.contains(&index) {
                    trace::record("shared_verification_hit", json!({"proposal_index":index}));
                }
                Some(super::verification::Resolution::from_shared(&identity.name))
            }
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
        resolved.push(resolution);
    }
    let mut accepted = HashSet::new();
    let mut external_results: Vec<(usize, Recommendation)> = Vec::new();
    // Preserve per-proposal Google-first semantics, but assess each source's candidates
    // together. Only books with no accepted Google candidate reach Open Library.
    for (provider, category, provider_name) in [
        (
            RecommendationSource::GoogleBooks,
            RecommendationCategory::GoogleBooks,
            "Google Books",
        ),
        (
            RecommendationSource::OpenLibrary,
            RecommendationCategory::OpenLibrary,
            "Open Library",
        ),
    ] {
        let mut owners = Vec::new();
        let mut candidates = Vec::new();
        for (index, proposal) in proposals.iter().enumerate() {
            if accepted.contains(&index) || failed_sources.contains(&index) {
                continue;
            }
            let Some(resolution) = &resolved[index] else {
                continue;
            };
            let started = std::time::Instant::now();
            let books = if let Some(identity) = &cached[index] {
                if identity
                    .editions
                    .first()
                    .is_none_or(|e| e.book.source != provider_name)
                {
                    continue;
                }
                identity.editions.clone()
            } else {
                let is_google = provider == RecommendationSource::GoogleBooks;
                let google_enabled = state.book_source.google_available();
                if is_google && !google_enabled {
                    continue;
                }
                let mut books = Vec::new();
                let probe_only =
                    is_google && lookup == LookupMode::CrossCheck && google[index].is_some();
                let queries = if probe_only {
                    vec![proposal.query()?]
                } else if is_google || !google_enabled {
                    lookup_queries(resolution, proposal)?
                } else {
                    vec![resolution.query()?]
                };
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
                for (variant, query) in queries.into_iter().enumerate() {
                    if is_google && google[index].is_some() && query == proposal.query()? {
                        books = google[index].take().expect("prefetched Google candidates");
                    } else {
                        trace::record(
                            "source_query",
                            json!({"provider":provider_name,"proposal_index":index,"query":query,"variant":variant}),
                        );
                        books = match tokio::time::timeout_at(
                            deadline,
                            state.book_source.search_recommendations(provider, &query),
                        )
                        .await
                        {
                            Ok(Ok(books)) => books,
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
                                failed_sources.insert(index);
                                books.clear();
                                break;
                            }
                        };
                    }
                    if books.iter().any(|e| {
                        e.book.source == provider_name
                            && !e.book.source_id.trim().is_empty()
                            && resolution.plausible(&e.book, proposal)
                            && e.book
                                .language
                                .as_deref()
                                .is_some_and(|l| language_matches(l, &source.language))
                    }) {
                        break;
                    }
                }
                books
            };
            if trace::enabled() {
                trace::record(
                    "source_result",
                    json!({"provider":provider_name,"proposal_index":index,"cached":cached[index].is_some(),"duration_ms":started.elapsed().as_millis(),"candidates":books.iter().map(|e|json!({"title":e.book.title,"authors":e.book.authors,"language":e.book.language,"source_id":e.book.source_id,"identity_match":resolution.matches(&e.book),"identity_review":!resolution.matches(&e.book) && resolution.plausible(&e.book,proposal),"language_allowed":e.book.language.as_deref().is_some_and(|l|language_matches(l,&source.language))})).collect::<Vec<_>>()}),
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
                owners.push(index);
                candidates.push(candidate);
            }
        }
        if candidates.is_empty() {
            continue;
        }
        let (additional, unexpected) = choose(state, source, turns, &candidates, true).await?;
        if !unexpected.is_empty() {
            return Err(INVALID_OUTPUT);
        }
        for book in additional {
            let selected = candidates
                .iter()
                .position(|candidate| shares_edition(&candidate.editions, &book.editions))
                .ok_or(INVALID_OUTPUT)?;
            let owner = owners[selected];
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
            accepted.insert(owner);
            if !external_results
                .iter()
                .any(|(_, other)| shares_edition(&book.editions, &other.editions))
            {
                external_results.push((owner, book));
            }
        }
    }
    if !failed_sources.is_empty() && results.is_empty() && external_results.is_empty() {
        return Err(SOURCE_FAILED);
    }
    external_results.sort_by_key(|(index, _)| *index);
    results.extend(external_results.into_iter().map(|(_, book)| book));
    Ok(finalize(results, &source.language))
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
        rules_version: if state.config.book_lookup_mode == LookupMode::GoogleFirst
            && state.book_web_search.is_some()
        {
            "book-recommendations-v16-google-first"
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
