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
use futures_util::{StreamExt, TryStreamExt, stream};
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
        }
    }
    pub(super) fn from_shared(name: &crate::books::verifications::VerifiedName) -> Self {
        Self {
            proposal: Proposal {
                title: name.title.clone(),
                author: name.author.clone(),
            },
            isbn: name.isbn.clone(),
            evidence: name.source_url.as_ref().map(|url| {
                json!({
                    "title":name.title,"author":name.author,"isbn":name.isbn,"source_url":url
                })
            }),
        }
    }
    pub(super) fn query(&self) -> Result<String, &'static str> {
        self.isbn.clone().map_or_else(|| self.proposal.query(), Ok)
    }
    pub(super) fn verified_author(&self) -> Option<&str> {
        self.isbn.as_ref()?;
        self.evidence.as_ref()?;
        Some(&self.proposal.author)
    }

    pub(super) fn has_isbn(&self) -> bool {
        self.isbn.is_some()
    }

    pub(super) fn plausible(&self, book: &BookCandidate, original: &Proposal) -> bool {
        if self.matches(book) {
            return true;
        }
        if self.has_isbn() {
            return false;
        }
        let Some(names) = book.authors.as_deref() else {
            return false;
        };
        super::selection::title_matches(&self.proposal.title, &book.title)
            && (super::selection::abbreviated_author(&self.proposal.author, names)
                || (self.evidence.is_some()
                    && super::knowledge::attested_latin_author(&self.proposal.author, names))
                || (self.evidence.is_some()
                    && super::selection::title_matches(&original.title, &book.title)
                    && (original.matches(book)
                        || super::selection::abbreviated_author(&original.author, names))))
    }

    pub(super) fn matches(&self, book: &BookCandidate) -> bool {
        match &self.isbn {
            Some(expected) => {
                book.isbn.as_deref().and_then(isbn13).as_ref() == Some(expected)
                    && (self.verified_author().is_some()
                        || book
                            .authors
                            .as_deref()
                            .is_some_and(|a| !a.trim().is_empty()))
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
}
fn field_supported(value: &str, page: &WebBookPage) -> bool {
    let key = normalized(value);
    !key.is_empty()
        && (normalized(&page.title).contains(&key) || normalized(&page.snippet).contains(&key))
}
// Require the actual ISBN-10 or ISBN-13 in a single field before conversion.
// Do not accept a substring of a longer identifier or merge title and snippet.
fn isbn_supported(value: &str, page: &WebBookPage) -> bool {
    let compact = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect::<String>()
    };
    let key = compact(value);
    [&page.title, &page.snippet].iter().any(|field| {
        let text = compact(field);
        text.match_indices(&key).any(|(start, _)| {
            !text[..start].ends_with(|c: char| c.is_ascii_digit())
                && !text[start + key.len()..].starts_with(|c: char| c.is_ascii_digit())
        })
    })
}

fn supported(
    choice: Choice,
    pages: &[WebBookPage],
) -> Result<(Resolution, Option<&'static str>), &'static str> {
    if choice.status == "author_conflict" {
        return Err("author_conflict");
    }
    if choice.status != "confirmed" {
        return Err("model_uncertain");
    }
    let page = pages
        .get(choice.source_index.ok_or("missing_source_index")?)
        .ok_or("source_index_out_of_range")?;
    let title = choice.title.ok_or("title_missing")?;
    let author = choice.author.ok_or("author_missing")?;
    let proposal = Proposal { title, author };
    proposal.query().map_err(|_| "unsafe_query_fields")?;
    if !field_supported(&proposal.title, page) {
        return Err("title_not_supported");
    }
    if !field_supported(&proposal.author, page) {
        return Err("author_not_supported");
    }
    // The public name pair must stand on its own. Never query a discarded number.
    let (isbn, discard) = match choice.isbn {
        None => (None, None),
        Some(value) => match isbn13(&value) {
            None => (None, Some("isbn_invalid")),
            Some(_) if !isbn_supported(&value, page) => (None, Some("isbn_not_in_source")),
            Some(canonical) => (Some(canonical), None),
        },
    };
    let evidence =
        json!({"title":proposal.title,"author":proposal.author,"isbn":isbn,"source_url":page.url});
    Ok((
        Resolution {
            proposal,
            isbn,
            evidence: Some(evidence),
        },
        discard,
    ))
}

pub(super) async fn resolve(
    state: &AppState,
    source: &Source,
    proposals: &[Proposal],
    indices: &[usize],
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
    let first = resolve_with(state, source, proposals, indices, search.as_ref(), "Brave").await;
    let Some(fallback) = &state.book_web_fallback else {
        return first;
    };
    let mut outcomes = match first {
        Ok(outcomes) => outcomes,
        Err(SOURCE_FAILED) => {
            return resolve_with(
                state,
                source,
                proposals,
                indices,
                fallback.as_ref(),
                "OpenAI",
            )
            .await;
        }
        Err(code) => return Err(code),
    };
    let retry: Vec<_> = outcomes
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            matches!(o.status, crate::books::verifications::Status::Unconfirmed).then_some(i)
        })
        .collect();
    if !retry.is_empty() {
        let books: Vec<_> = retry.iter().map(|&i| proposals[i].clone()).collect();
        let ids: Vec<_> = retry.iter().map(|&i| indices[i]).collect();
        if let Ok(second) =
            resolve_with(state, source, &books, &ids, fallback.as_ref(), "OpenAI").await
        {
            for (i, outcome) in retry.into_iter().zip(second) {
                outcomes[i] = outcome;
            }
        }
    }
    Ok(outcomes)
}
async fn resolve_with(
    state: &AppState,
    source: &Source,
    proposals: &[Proposal],
    indices: &[usize],
    search: &dyn crate::books::web_search::BookWebSearch,
    provider: &str,
) -> Result<Vec<Outcome>, &'static str> {
    let mut jobs = Vec::new();
    for proposal in proposals {
        jobs.push(async move {
            let query = proposal.query()?;
            trace::record("web_query", json!({"provider":provider,"query":query}));
            // Unquoted public metadata allows the search engine to correct spelling.
            let results = tokio::time::timeout(
                std::time::Duration::from_secs(if provider == "Brave" { 10 } else { 26 }),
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
                json!({"provider":provider,"count":results.len()}),
            );
            Ok::<_, &'static str>(results)
        });
    }
    let pages = stream::iter(jobs)
        .buffered(super::selection::SEARCH_CONCURRENCY)
        .try_collect::<Vec<_>>()
        .await?;
    if pages.iter().all(Vec::is_empty) {
        for &index in indices {
            trace::record(
                "web_verification",
                json!({"proposal_index":index,"accepted":false,"model_status":null,
                    "source_count":0,"source_index":null,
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
                            "source_index": {"type": ["integer", "null"]}
                        },
                        "required": ["id", "status", "title", "author", "isbn", "source_index"]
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
        let checked = supported(choice, &pages[id]);
        let rejection_reason = checked.as_ref().err().copied();
        let (resolution, discard) = match checked {
            Ok((resolution, discard)) => (Some(resolution), discard),
            Err(_) => (None, None),
        };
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
            json!({"proposal_index":indices[id],"accepted":resolved[id].resolution.is_some(),
                "model_status":model_status,"source_count":pages[id].len(),
                "source_index":source_index,"rejection_reason":rejection_reason,"isbn_discard_reason":discard,
                "isbn":resolved[id].resolution.as_ref().and_then(|r|r.isbn.as_ref()),
                "title":resolved[id].resolution.as_ref().map(|r|&r.proposal.title)}),
        );
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attested_bilingual_name_only_admits_a_full_author_for_review() {
        let original = Proposal {
            title: "分配與責任".into(),
            author: "合成作者".into(),
        };
        let mut resolution = Resolution::original(Proposal {
            title: "分配與責任：機會與努力".into(),
            author: "合成作者（Synthetic Author）".into(),
        });
        let mut book = BookCandidate {
            title: "分配與責任: 機會與努力".into(),
            authors: Some("Synthetic Author".into()),
            language: Some("zh".into()),
            source: "Google Books".into(),
            source_id: "fixture".into(),
            isbn: None,
            description: None,
            publication_year: None,
            source_url: None,
        };
        assert!(!resolution.plausible(&book, &original));
        resolution.evidence = Some(json!({"source_url":"https://publisher.example.test/book"}));
        assert!(!resolution.matches(&book));
        assert!(resolution.plausible(&book, &original));
        for name in [
            "Author",
            "Different Author",
            "譯者：Synthetic Author",
            "編者：Synthetic Author",
        ] {
            book.authors = Some(name.into());
            assert!(!resolution.plausible(&book, &original));
        }
        book.authors = Some("Synthetic Author".into());
        book.title = "分配與責任：讀書指南".into();
        assert!(!resolution.plausible(&book, &original));
        book.title = resolution.proposal.title.clone();
        book.isbn = Some("9780140449334".into());
        resolution.isbn = Some("9780306406157".into());
        assert!(!resolution.plausible(&book, &original));
    }
}
