//! Public-book evidence resolution; never send dialogue or summaries to search/extraction.
use super::{
    selection::{AI_FAILED, INVALID_OUTPUT, Proposal, SOURCE_FAILED, normalized},
    store::Source,
    trace,
};
use crate::{
    AppState,
    ai::{AiError, StructuredRequest},
    books::sources::{BookCandidate, isbn13},
    books::web_search::WebBookPage,
    observability::diagnostics::AiActivity,
};
use serde::Deserialize;
use serde_json::json;

const PROMPT: &str = include_str!("verification_prompt.txt");

pub(super) struct Outcome {
    pub(super) resolution: Option<Resolution>,
    pub(super) status: crate::books::verifications::Status,
}

pub(super) struct Resolution {
    pub(super) proposal: Proposal,
    isbn: Option<String>,
    pub(super) evidence: Option<serde_json::Value>,
}
impl Resolution {
    pub(super) fn original(proposal: Proposal) -> Self {
        Self {
            proposal,
            isbn: None,
            evidence: None,
        }
    }

    pub(super) fn shared_name(&self) -> crate::books::verifications::VerifiedName {
        crate::books::verifications::VerifiedName {
            title: self.proposal.title.clone(),
            author: self.proposal.author.clone(),
            isbn: self.isbn.clone(),
            source_url: self
                .evidence
                .as_ref()
                .and_then(|e| e["source_url"].as_str())
                .map(str::to_owned),
            quote: self
                .evidence
                .as_ref()
                .and_then(|e| e["quote"].as_str())
                .map(str::to_owned),
        }
    }
    pub(super) fn from_shared(name: &crate::books::verifications::VerifiedName) -> Self {
        Self {
            proposal: Proposal { title: name.title.clone(), author: name.author.clone() },
            isbn: name.isbn.clone(),
            evidence: name.source_url.as_ref().zip(name.quote.as_ref()).map(|(url, quote)| json!({
                "title":name.title,"author":name.author,"isbn":name.isbn,"source_url":url,"quote":quote
            })),
        }
    }
    pub(super) fn query(&self) -> Result<String, &'static str> {
        self.isbn.clone().map_or_else(|| self.proposal.query(), Ok)
    }
    pub(super) fn matches(&self, book: &BookCandidate) -> bool {
        match &self.isbn {
            Some(expected) => {
                book.isbn.as_deref().and_then(isbn13).as_ref() == Some(expected)
                    && book
                        .authors
                        .as_deref()
                        .is_some_and(|a| !a.trim().is_empty())
            }
            None => self.proposal.matches(book),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    books: Vec<Choice>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    id: usize,
    status: String,
    title: Option<String>,
    author: Option<String>,
    isbn: Option<String>,
    source_index: Option<usize>,
    quote: String,
}
fn field_supported(value: &str, limit: usize, text: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= limit
        && !value.chars().any(char::is_control)
        && !value.contains("://")
        && !value.contains('@')
        && crate::ai::pii::mask(value.to_owned()) == value
        && !normalized(value).is_empty()
        && normalized(text).contains(&normalized(value))
}
fn supported(choice: Choice, pages: &[WebBookPage]) -> Result<Resolution, &'static str> {
    if choice.status == "author_conflict" {
        return Err("author_conflict");
    }
    if choice.status != "confirmed" {
        return Err("model_uncertain");
    }
    let page = pages
        .get(choice.source_index.ok_or("missing_source_index")?)
        .ok_or("source_index_out_of_range")?;
    let text = format!("{}\n{}", page.title, page.snippet);
    if choice.quote.is_empty() {
        return Err("quote_empty");
    }
    if choice.quote.chars().count() > 180 {
        return Err("quote_too_long");
    }
    if !text.contains(&choice.quote) {
        return Err("quote_not_in_source");
    }
    let title = choice.title.ok_or("title_missing")?;
    let author = choice.author.ok_or("author_missing")?;
    if !field_supported(&title, 240, &choice.quote) {
        return Err("title_not_supported");
    }
    if !field_supported(&author, 120, &choice.quote) {
        return Err("author_not_supported");
    }
    let isbn = match choice.isbn {
        Some(value) => {
            let canonical = isbn13(&value).ok_or("isbn_invalid")?;
            // Check the cited number itself; conversion of ISBN-10 is allowed afterwards.
            if !normalized(&choice.quote).contains(&normalized(&value)) {
                return Err("isbn_not_in_quote");
            }
            Some(canonical)
        }
        None => None,
    };
    let evidence = json!({"title":title,"author":author,"isbn":isbn,"source_url":page.url,"quote":choice.quote});
    let resolution = Resolution {
        proposal: Proposal { title, author },
        isbn,
        evidence: Some(evidence),
    };
    resolution.query().map_err(|_| "unsafe_query_fields")?;
    Ok(resolution)
}

pub(super) async fn resolve(
    state: &AppState,
    source: &Source,
    proposals: &[Proposal],
) -> Result<Vec<Outcome>, &'static str> {
    let Some(search) = &state.book_web_search else {
        return Ok(proposals
            .iter()
            .cloned()
            .map(|proposal| Outcome {
                status: crate::books::verifications::Status::Unconfirmed,
                resolution: Some(Resolution::original(proposal)),
            })
            .collect());
    };
    if proposals.is_empty() {
        return Ok(Vec::new());
    }
    let mut pages = Vec::new();
    for proposal in proposals {
        let query = proposal.query()?;
        trace::record("web_query", json!({"provider":"Brave","query":query}));
        // Unquoted public metadata allows the search engine to correct spelling.
        let results = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            search.search(
                &format!("{} {}", proposal.title, proposal.author),
                &source.language,
            ),
        )
        .await
        .map_err(|_| SOURCE_FAILED)?
        .map_err(|_| SOURCE_FAILED)?;
        trace::record(
            "web_results",
            json!({"provider":"Brave","count":results.len()}),
        );
        pages.push(results);
    }
    if pages.iter().all(Vec::is_empty) {
        for id in 0..proposals.len() {
            trace::record(
                "web_verification",
                json!({"proposal_index":id,"accepted":false,"model_status":null,
                    "source_count":0,"source_index":null,"quote_chars":0,
                    "rejection_reason":"no_search_results","isbn":null,"title":null}),
            );
        }
        return Ok((0..proposals.len())
            .map(|_| Outcome {
                resolution: None,
                status: crate::books::verifications::Status::Unconfirmed,
            })
            .collect());
    }
    let cases: Vec<_> = proposals
        .iter()
        .zip(&pages)
        .enumerate()
        .map(|(id, (proposal, sources))| {
            json!({
                "id": id,
                "title": proposal.title,
                "author": proposal.author,
                "sources": sources,
            })
        })
        .collect();
    let input = json!({"cases": cases});
    if input.to_string().len() > 48_000 {
        return Err(INVALID_OUTPUT);
    }
    let nullable = json!({"type":["string","null"]});
    let req = StructuredRequest {
        name: "book_verification".into(),
        system: PROMPT.into(),
        input,
        schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "books": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "id": {"type": "integer"},
                            "status": {"type": "string", "enum": ["confirmed", "uncertain", "author_conflict"]},
                            "title": nullable,
                            "author": nullable,
                            "isbn": nullable,
                            "source_index": {"type": ["integer", "null"]},
                            "quote": {"type": "string"}
                        },
                        "required": ["id", "status", "title", "author", "isbn", "source_index", "quote"]
                    }
                }
            },
            "required": ["books"]
        }),
    };
    let activity = AiActivity::new(
        "book_verification",
        Some(source.user_id),
        source.classroom_id,
    )
    .statuses(202, 202);
    let route = state
        .ai_for_conversation(source.classroom_id, Some(source.id))
        .await
        .map_err(|error| {
            activity.record_unreached(state, &error);
            AI_FAILED
        })?;
    let answer: Answer = activity
        .run(state, Some(&route.model), 0, async {
            let completion =
                tokio::time::timeout(state.config.ai_total_timeout, route.ai.complete_json(req))
                    .await
                    .map_err(|_| {
                        AiError::classified(crate::observability::diagnostics::Failure::Timeout)
                    })??;
            serde_json::from_str(&completion.content).map_err(|_| AiError::invalid_output())
        })
        .await
        .map_err(|error| {
            if error.class == crate::observability::diagnostics::Failure::InvalidOutput {
                INVALID_OUTPUT
            } else {
                AI_FAILED
            }
        })?;
    if answer.books.len() != proposals.len() {
        return Err(INVALID_OUTPUT);
    }
    let mut seen = std::collections::HashSet::new();
    let mut resolved: Vec<Outcome> = (0..proposals.len())
        .map(|_| Outcome {
            resolution: None,
            status: crate::books::verifications::Status::Unconfirmed,
        })
        .collect();
    for choice in answer.books {
        let id = choice.id;
        if id >= pages.len()
            || !seen.insert(id)
            || !matches!(
                choice.status.as_str(),
                "confirmed" | "uncertain" | "author_conflict"
            )
        {
            return Err(INVALID_OUTPUT);
        }
        let conflict = choice.status == "author_conflict";
        let model_status = choice.status.clone();
        let source_index = choice.source_index;
        let quote_chars = choice.quote.chars().count();
        let checked = supported(choice, &pages[id]);
        let rejection_reason = checked.as_ref().err().copied();
        let resolution = checked.ok();
        let status = if conflict {
            crate::books::verifications::Status::Conflict
        } else if resolution.is_some() {
            crate::books::verifications::Status::NameConfirmed
        } else {
            crate::books::verifications::Status::Unconfirmed
        };
        resolved[id] = Outcome { resolution, status };
        trace::record(
            "web_verification",
            json!({"proposal_index":id,"accepted":resolved[id].resolution.is_some(),
                "model_status":model_status,"source_count":pages[id].len(),
                "source_index":source_index,"quote_chars":quote_chars,"rejection_reason":rejection_reason,
                "isbn":resolved[id].resolution.as_ref().and_then(|r|r.isbn.as_ref()),
                "title":resolved[id].resolution.as_ref().map(|r|&r.proposal.title)}),
        );
    }
    Ok(resolved)
}
