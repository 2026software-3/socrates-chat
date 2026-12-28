//! Structured request construction, input-budget shrinking, and model output validation.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai::{ChatRole, ChatTurn, StructuredRequest};

use super::super::{ProposalMode, Recommendation, RecommendationCategory, store::Source, trace};
use super::{
    INVALID_OUTPUT, MAX_INPUT_BYTES, MAX_RECOMMENDATIONS, candidates::Candidate, matching::Proposal,
};

const CONTENT_LIMITS: [usize; 9] = [16000, 8000, 4000, 2000, 1000, 500, 250, 128, 0];
pub(super) const PROMPT: &str = include_str!("../selection_prompt.txt");

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Phase {
    Catalog,
    External,
    Proposals,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pick {
    pub(super) score: u8,
    pub(super) id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choices {
    pub(super) picks: Vec<Pick>,
    #[serde(default)]
    pub(super) verified_ids: Vec<String>,
    pub(super) proposals: Vec<Proposal>,
    #[serde(default)]
    pub(super) content_requests: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Written {
    pub(super) items: Vec<Invitation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Invitation {
    pub(super) id: String,
    pub(super) reason: String,
    pub(super) question: String,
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
                "saved_content": !candidate.web_content.is_empty(),
                "web_content": candidate.web_content.iter().take(if content_limit == 0 { 0 } else { (content_limit / 1200).clamp(1, 5) }).map(|page| json!({
                    "title":page.title,"url":page.url,"snippet":excerpt(&page.snippet,content_limit)
                })).collect::<Vec<_>>(),
            })
        })
        .collect()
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
        input["candidates"] = json!(candidate_input(candidates, limit));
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

pub(super) fn make_request(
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
                    "properties": { "id": {"type":"string"}, "score":{"type":"integer","minimum":0,"maximum":100} },
                    "required":["id","score"]
                }},
                "verified_ids":{"type":"array","items":{"type":"string"}},
                "content_requests": {"type":"array","maxItems":5,"items":{"type":"string"}},
                "proposals": { "type": "array", "items": {
                    "type": "object", "additionalProperties": false,
                    "properties": {"title": {"type":"string"}, "author": {"type":"string"}},
                    "required": ["title", "author"]
                }}
            },
            "required":["picks","proposals","content_requests","verified_ids"]
        }),
    })
}

pub(super) fn materialize(
    choices: Choices,
    candidates: &[Candidate],
) -> Result<(Vec<Recommendation>, Vec<Proposal>), &'static str> {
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
    if choices.proposals.len() > MAX_RECOMMENDATIONS {
        return Err(INVALID_OUTPUT);
    }
    for proposal in &choices.proposals {
        proposal.query()?;
    }
    Ok((results, choices.proposals))
}

pub(super) fn writing_request(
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

pub(super) fn apply_writing(
    books: &mut [Recommendation],
    written: Written,
) -> Result<(), &'static str> {
    if written.items.len() != books.len() {
        return Err(INVALID_OUTPUT);
    }
    let mut seen = HashSet::new();
    for item in written.items {
        let id = item.id.parse::<usize>().map_err(|_| INVALID_OUTPUT)?;
        let book = books.get_mut(id).ok_or(INVALID_OUTPUT)?;
        let reason = item.reason.trim();
        let question = item.question.trim();
        if id.to_string() != item.id
            || !seen.insert(id)
            || reason.is_empty()
            || question.is_empty()
            || reason.chars().count() > 1000
            || question.chars().count() > 500
        {
            return Err(INVALID_OUTPUT);
        }
        book.reason = reason.to_owned();
        book.question = question.to_owned();
    }
    Ok(())
}
