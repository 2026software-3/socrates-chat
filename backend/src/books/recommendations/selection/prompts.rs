//! Structured request construction, input-budget shrinking, and model output validation.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai::{ChatRole, ChatTurn, StructuredRequest};

use super::super::{
    ProposalMode, Recommendation, RecommendationCategory, knowledge, store::Source, trace,
};
use super::{
    INVALID_OUTPUT, MAX_INPUT_BYTES, MAX_RECOMMENDATIONS,
    candidates::{Candidate, source_mentions_title},
    matching::{Proposal, author_matches, book_key, title_matches},
};

pub(super) fn selection_prompt(phase: Phase, mode: ProposalMode) -> String {
    let independent = phase == Phase::Proposals;
    let template = if independent {
        include_str!("../proposal_prompt.txt")
    } else {
        PROMPT
    };
    let focus = include_str!("../focus.txt");
    format!(
        "{}\n{focus}",
        template.replace("{{PROPOSAL_RULE}}", mode.instruction(independent))
    )
}

const CONTENT_LIMITS: [usize; 9] = [16000, 8000, 4000, 2000, 1000, 500, 250, 128, 0];
pub(super) const PROMPT: &str = include_str!("../selection_prompt.txt");

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[doc(hidden)]
pub enum Phase {
    Catalog,
    External,
    Proposals,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[doc(hidden)]
pub struct Pick {
    #[serde(default)]
    pub(super) passage_ids: Vec<usize>,
    pub(super) score: u8,
    pub(super) id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[doc(hidden)]
pub struct Choices {
    #[serde(default)]
    pub(super) translation_ids: Vec<String>,
    #[serde(default)]
    pub(super) rejections: Vec<Rejection>,
    pub(super) picks: Vec<Pick>,
    #[serde(default)]
    pub(super) verified_ids: Vec<String>,
    pub(super) proposals: Vec<Proposal>,
    #[serde(default)]
    pub content_requests: Vec<String>,
}

#[derive(Deserialize)]
#[doc(hidden)]
pub struct Rejection {
    pub(super) id: String,
    pub(super) reason: String,
}

pub(super) const REASONS: &[&str] = &[
    "identity_uncertain",
    "author_conflict",
    "different_work",
    "derivative",
    "low_relevance",
    "duplicate",
    "language_preference",
    "rank_limit",
];

/// Proposals that may be looked up, and why any nomination was lost.
#[derive(Default)]
#[doc(hidden)]
pub struct Nominations {
    pub proposals: Vec<Proposal>,
    pub error: Option<&'static str>,
}

impl Nominations {
    pub(super) fn failed(error: &'static str) -> Self {
        Self {
            proposals: Vec::new(),
            error: Some(error),
        }
    }

    /// Skip a proposal whose title or author may not leave for a book source.
    pub(super) fn check(proposals: Vec<Proposal>) -> Self {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[doc(hidden)]
pub struct Written {
    pub items: Vec<Invitation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[doc(hidden)]
pub struct Invitation {
    pub id: String,
    pub reason: String,
    pub question: String,
}

#[derive(Serialize)]
pub(super) struct Context<'a> {
    pub(super) topic: &'a str,
    pub(super) guiding_questions: &'a [String],
    pub(super) language: &'a str,
    pub(super) summary: Value,
    pub(super) dialogue: Option<Value>,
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
            let mut value = json!({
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
            if let Some(evidence) = &candidate.verification {
                if let Some(title) = evidence["title"].as_str() {
                    value["verified_title_matches"] = json!(title_matches(title, &edition.title));
                }
                if let Some((name, credit)) =
                    evidence["author"].as_str().zip(edition.authors.as_deref())
                {
                    value["verified_author_matches"] = json!(
                        author_matches(name, credit)
                            || knowledge::attested_latin_author(credit, name)
                            || knowledge::attested_latin_author(name, credit)
                    );
                }
            }
            if let Some(original) = candidate.proposal.as_ref().and_then(Proposal::original_work) {
                value["original_title_in_source_description"] =
                    json!(source_mentions_title(candidate, &book_key(&original.title)));
            }
            value
        })
        .collect()
}

pub(super) fn record_sizes(input: &Value) {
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

pub(super) fn discussion<'a>(source: &'a Source, turns: &[ChatTurn]) -> Context<'a> {
    let dialogue = turns
        .iter()
        .map(|turn| {
            json!({
                "role": match turn.role { ChatRole::User => "student", ChatRole::Assistant => "assistant" },
                "content": turn.content
            })
        })
        .collect::<Vec<_>>();
    Context {
        topic: &source.title,
        guiding_questions: &source.guiding_questions,
        language: &source.language,
        summary: json!({"stance":source.stance, "reasons":source.reasons,"claim":source.claim}),
        dialogue: Some(json!(dialogue)),
    }
}

struct BudgetFit {
    initial_bytes: usize,
    final_bytes: usize,
    content_limit: usize,
    within_budget: bool,
}

fn fit_candidates_within_budget(
    input: &mut Value,
    candidates: &[Candidate],
    max_input: usize,
) -> BudgetFit {
    let mut initial_bytes = 0;
    let mut final_bytes = 0;
    let mut content_limit = CONTENT_LIMITS[0];
    for (step, &limit) in CONTENT_LIMITS.iter().enumerate() {
        let mut books = candidate_input(candidates, limit);
        if input["phase"] == "writing" {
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
        }
        input["candidates"] = Value::Array(books);

        content_limit = limit;
        final_bytes = input.to_string().len();
        if step == 0 {
            initial_bytes = final_bytes;
        }
        if final_bytes <= max_input {
            return BudgetFit {
                initial_bytes,
                final_bytes,
                content_limit,
                within_budget: true,
            };
        }
    }
    BudgetFit {
        initial_bytes,
        final_bytes,
        content_limit,
        within_budget: false,
    }
}

#[doc(hidden)]
pub fn make_request(
    source: &Source,
    turns: &[ChatTurn],
    candidates: &[Candidate],
    phase: Phase,
    mode: ProposalMode,
) -> Result<StructuredRequest, &'static str> {
    let context = discussion(source, turns);
    // Charge the book payload separately so it cannot displace student or assistant turns.
    let max_input = MAX_INPUT_BYTES + json!(context.dialogue).to_string().len();
    let mut input = json!({
        "context": context,
        "candidates": [],
        "phase": phase,
        "content_search_available": true,
        "content_search_complete": false
    });
    let fit = fit_candidates_within_budget(&mut input, candidates, max_input);
    trace::record(
        "input_budget",
        json!({
            "phase":phase,
            "initial_input_bytes":fit.initial_bytes,"final_input_bytes":fit.final_bytes,
            "max_input_bytes":max_input,"within_budget":fit.within_budget,
            "dialogue_message_count":turns.len(),
            "dialogue_content_bytes":turns.iter().map(|turn|turn.content.len()).sum::<usize>(),
            "book_content_limit_bytes":fit.content_limit,"dialogue_included":context.dialogue.is_some(),
            "dialogue_omission_reason":if context.dialogue.is_none() {Some("input_budget_exceeded")} else {None}
        }),
    );
    if !fit.within_budget {
        return Err(INVALID_OUTPUT);
    }
    Ok(StructuredRequest {
        // Anthropic rejects numeric bounds and maxItems. Keep the limits in
        // the prompts and enforce them in materialize and use_passages.
        name: "book_recommendations".into(),
        system: selection_prompt(phase, mode),
        input,
        schema: json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "picks": { "type": "array", "items": {
                    "type": "object", "additionalProperties": false,
                    "properties": { "id": {"type":"string"}, "score":{"type":"integer"} },
                    "required":["id","score"]
                }},
                "verified_ids":{"type":"array","items":{"type":"string"}},
                "content_requests": {"type":"array","items":{"type":"string"}},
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

// Select original passages, never an LLM paraphrase. Keep the mapping local to
// this request: IDs restart at zero for each candidate and each provider batch.
#[doc(hidden)]
pub fn passages(text: &str) -> Vec<&str> {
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

pub(super) fn offer_passages(req: &mut StructuredRequest) -> Vec<Vec<String>> {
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
        pick["properties"]["passage_ids"] = json!({"type":"array","items":{"type":"integer"}});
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

#[doc(hidden)]
pub fn use_passages(choices: &Choices, offered: &[Vec<String>], candidates: &mut [Candidate]) {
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

#[doc(hidden)]
pub fn materialize(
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

#[doc(hidden)]
pub fn writing_request(
    context: &Value,
    candidates: &[Candidate],
) -> Result<StructuredRequest, &'static str> {
    let max_input = MAX_INPUT_BYTES + context["dialogue"].to_string().len();
    let mut input = json!({"phase":"writing","context":context});
    let fit = fit_candidates_within_budget(&mut input, candidates, max_input);
    if !fit.within_budget {
        return Err(INVALID_OUTPUT);
    }
    Ok(StructuredRequest {
        name: "book_recommendation_reasons".into(),
        system: include_str!("../writing_prompt.txt").into(),
        input,
        schema: json!({"type":"object","additionalProperties":false,"required":["items"],
        "properties":{"items":{"type":"array","items":{"type":"object","additionalProperties":false,
        "properties":{"id":{"type":"string"},"reason":{"type":"string"},"question":{"type":"string"}},
        "required":["id","reason","question"]}}}}),
    })
}

pub(super) fn render_book_title(text: &str, title: &str) -> String {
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

#[doc(hidden)]
pub fn apply_writing(books: &mut [Recommendation], written: Written) -> Result<(), &'static str> {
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
