//! Multi-stage recommendation pipeline: catalog selection, external verification, and writing.
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use uuid::Uuid;

use futures_util::{FutureExt, StreamExt, TryStreamExt, stream};
use serde_json::json;
use tokio::time::timeout;

use crate::{
    AppState,
    ai::{ChatTurn, StructuredRequest},
    books::{
        sources::{
            BookSourceError, GoogleBatch, GoogleTail, RecommendationEdition, RecommendationSource,
        },
        verifications::{Identity, Key as VerificationKey, Status as VerificationStatus},
    },
};

use super::super::{
    Edition, LookupMode, ProposalMode, RULES_VERSION, Recommendation, RecommendationCategory,
    complete_structured, content, knowledge,
    store::Source,
    trace,
    verification::{self, Outcome as VerificationOutcome, Pages, Resolution},
};
use super::{
    INVALID_OUTPUT, MAX_RECOMMENDATIONS, SEARCH_CONCURRENCY, SOURCE_FAILED,
    candidates::{
        Candidate, displayed_edition, external_candidates, finalize, has_native_edition,
        matches_published_name, shares_edition, source_mentions_title, writing_candidates,
    },
    matching::{
        Proposal, author_matches, authors, book_key, derivative, google_query_key,
        language_matches, lookup_queries, native_language_matches, title_matches,
        translated_candidate,
    },
    prompts::{
        Choices, Nominations, Phase, REASONS, apply_writing, discussion, make_request, materialize,
        offer_passages, record_sizes, use_passages, writing_request,
    },
};

async fn complete<T: serde::de::DeserializeOwned + Send>(
    state: &AppState,
    source: &Source,
    req: StructuredRequest,
) -> Result<T, &'static str> {
    complete_structured(state, source, "book_recommendations", req, true).await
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

async fn choose(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &[Candidate],
    external: bool,
) -> Result<(Vec<Recommendation>, Nominations, Vec<usize>), &'static str> {
    let mut candidates = candidates.to_vec();
    content::load(&state.pool, &source.language, &mut candidates).await;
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

// An exact catalog match saves a lookup, but never establishes a permanent alias.
fn catalog_has_translation(local: &[Candidate], language: &str, proposal: &Proposal) -> bool {
    let title = book_key(&proposal.title);
    if local
        .iter()
        .flat_map(|c| &c.alternate_names)
        .any(|(t, credit)| *t == title && knowledge::matches_credit(credit, &proposal.author))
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
        author_matches(author, credit) || knowledge::attested_latin_author(credit, author)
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

#[derive(Clone, Copy)]
struct GenerationContext<'a> {
    state: &'a AppState,
    source: &'a Source,
    turns: &'a [ChatTurn],
    local: &'a [Candidate],
    lookup: LookupMode,
    catalog_picked: &'a AtomicBool,
}

async fn lookup_cached_identities(
    ctx: &GenerationContext<'_>,
    proposals: &mut Vec<Proposal>,
    suggested: Vec<Proposal>,
) -> (Vec<Option<Identity>>, HashSet<usize>) {
    let (source, state, lookup, local) = (ctx.source, ctx.state, ctx.lookup, ctx.local);
    let cache = trace::stage("external_cache");
    let mut cached = Vec::new();
    let mut known = HashSet::new();
    let mut reads = Vec::new();
    for (index, proposal) in proposals.iter().enumerate() {
        reads.push(async move {
            match knowledge::find(&state.pool, &source.language, proposal).await {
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
            let Ok(Some(hit)) = knowledge::find(&state.pool, &source.language, &suggested).await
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
    (cached, known)
}

struct PrecheckOutcome {
    google: Vec<Option<GoogleBatch>>,
    sufficient: Vec<bool>,
    failed_sources: HashSet<usize>,
    indices: Vec<usize>,
    missing: Vec<Proposal>,
    pages: Vec<Pages>,
}

async fn run_precheck_and_web_search(
    ctx: &GenerationContext<'_>,
    proposals: &[Proposal],
    cached: &[Option<Identity>],
) -> Result<PrecheckOutcome, &'static str> {
    let mut outcome = PrecheckOutcome {
        google: vec![None; proposals.len()],
        sufficient: vec![false; proposals.len()],
        failed_sources: HashSet::new(),
        indices: Vec::new(),
        missing: Vec::new(),
        pages: Vec::new(),
    };
    let precheck = matches!(ctx.lookup, LookupMode::GoogleFirst | LookupMode::CrossCheck)
        && ctx.state.book_web_search.is_some()
        && ctx.state.book_source.google_available();
    // One concurrency slot per proposal through both providers. Preserve the
    // original order for the single batched identity check, even on a slow first hit.
    let mut jobs = Vec::new();
    for (index, proposal) in proposals.iter().enumerate() {
        if cached[index].is_some() {
            continue;
        }
        let query = proposal.query()?;
        let ctx = *ctx;
        jobs.push(trace::PROPOSAL_INDEX.scope(index, async move {
            let batch = if precheck && !proposal.translation_lookup {
                trace::record("google_precheck", json!({"proposal_index":index}));
                let probe = timeout(Duration::from_secs(10), async {
                    if ctx.lookup == LookupMode::CrossCheck {
                        ctx.state
                            .book_source
                            .search_recommendations(RecommendationSource::GoogleBooks, &query)
                            .await
                            .map(GoogleBatch::complete)
                    } else {
                        google_candidates(
                            ctx.state,
                            &query,
                            proposal,
                            &ctx.source.language,
                            ctx.local,
                        )
                        .await
                    }
                })
                .await;
                let Ok(Ok(batch)) = probe else {
                    trace::record("source_error", json!({"provider":"Google Books","proposal_index":index,"class":if probe.is_err(){"timeout"}else{"provider_failure"}}));
                    return (index, Err(()));
                };
                let skip_web = ctx.lookup == LookupMode::GoogleFirst
                    && batch.books.iter().any(|e| {
                        proposal.matches(&e.book)
                            && e.book
                                .language
                                .as_deref()
                                .is_some_and(|l| language_matches(l, &ctx.source.language))
                    });
                trace::record(
                    "google_precheck_result",
                    json!({"proposal_index":index,"count":batch.books.len(),"skip_web":skip_web}),
                );
                if skip_web {
                    return (index, Ok((Some(batch), None)));
                }
                Some(batch)
            } else {
                None
            };
            let result = match &ctx.state.book_web_search {
                Some(search) => {
                    verification::search_one(search.as_ref(), ctx.source, proposal, "Brave").await
                }
                None => Ok(Vec::new()),
            };
            (index, Ok((batch, Some(result))))
        }));
    }
    let mut probes = stream::iter(jobs)
        .buffer_unordered(SEARCH_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
    probes.sort_by_key(|(index, _)| *index);
    for (index, probe) in probes {
        let Ok((batch, web)) = probe else {
            outcome.failed_sources.insert(index);
            continue;
        };
        outcome.google[index] = batch;
        if let Some(result) = web {
            outcome.indices.push(index);
            outcome.missing.push(proposals[index].clone());
            outcome.pages.push(result);
        } else {
            outcome.sufficient[index] = true;
        }
    }
    Ok(outcome)
}

async fn resolve_web_verifications(
    ctx: &GenerationContext<'_>,
    proposals: &[Proposal],
    cached: &mut [Option<Identity>],
    known: &HashSet<usize>,
    precheck: &mut PrecheckOutcome,
) -> Result<Vec<Option<Resolution>>, &'static str> {
    let indices = std::mem::take(&mut precheck.indices);
    let missing = std::mem::take(&mut precheck.missing);
    let pages = std::mem::take(&mut precheck.pages);
    let mut fresh =
        match verification::resolve(ctx.state, ctx.source, &missing, &indices, pages).await {
            Ok(outcomes) => outcomes.into_iter(),
            Err(code) => {
                trace::record("web_verification_fallback", json!({"reason":code}));
                let status = if code == SOURCE_FAILED {
                    VerificationStatus::SourceFailed
                } else {
                    VerificationStatus::Unconfirmed
                };
                missing
                    .iter()
                    .cloned()
                    .map(|proposal| VerificationOutcome {
                        status,
                        resolution: Some(Resolution::original(proposal)),
                    })
                    .collect::<Vec<_>>()
                    .into_iter()
            }
        };
    let mut resolved = Vec::with_capacity(proposals.len());
    for (index, hit) in cached.iter_mut().enumerate() {
        let resolution = match hit {
            Some(identity) => {
                if !known.contains(&index) {
                    trace::record("shared_verification_hit", json!({"proposal_index":index}));
                }
                Some(Resolution::from_shared(&identity.name))
            }
            None if precheck.failed_sources.contains(&index)
                && ctx.lookup == LookupMode::GoogleFirst =>
            {
                Some(Resolution::original(proposals[index].clone()))
            }
            None if precheck.failed_sources.contains(&index) => None,
            None if precheck.sufficient[index] => {
                Some(Resolution::original(proposals[index].clone()))
            }
            None => {
                let outcome = fresh.next().expect("one resolution per proposal");
                save_verification(
                    ctx.state,
                    ctx.source,
                    &proposals[index],
                    outcome.status,
                    outcome.resolution.as_ref(),
                    &[],
                )
                .await;
                if matches!(ctx.lookup, LookupMode::Fallback | LookupMode::GoogleFirst)
                    && outcome.resolution.is_none()
                    && matches!(outcome.status, VerificationStatus::Unconfirmed)
                {
                    trace::record("original_name_retry", json!({"proposal_index":index}));
                    Some(Resolution::original(proposals[index].clone()))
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
            && ctx.lookup != LookupMode::CrossCheck
            && let Some(verified) = &resolution
            && verified.evidence.is_some()
            && (verified.has_isbn() || verified.proposal.query()? != proposals[index].query()?)
        {
            match knowledge::find(&ctx.state.pool, &ctx.source.language, &verified.proposal).await {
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
    Ok(resolved)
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

#[derive(Clone, Copy)]
struct ProviderPass {
    provider: RecommendationSource,
    category: RecommendationCategory,
    name: &'static str,
    resume: bool,
}

struct ExternalState<'a> {
    ctx: GenerationContext<'a>,
    proposals: &'a [Proposal],
    cached: &'a [Option<Identity>],
    known: &'a HashSet<usize>,
    resolved: &'a [Option<Resolution>],
    searches: Vec<GoogleSearch>,
    nominated_count: usize,
    carried: Vec<(usize, Candidate)>,
    pending: Vec<Option<GoogleTail>>,
    failed_sources: HashSet<usize>,
    accepted: HashSet<usize>,
    confirmed_google: HashSet<usize>,
    external_results: Vec<(usize, Recommendation)>,
}

struct ProposalFetch<'a> {
    index: usize,
    proposal: &'a Proposal,
    resolution: &'a Resolution,
    cached_entry: Option<&'a Identity>,
    search: &'a mut GoogleSearch,
    stage_variants: bool,
    ol_deadline: Option<tokio::time::Instant>,
    remaining: Option<GoogleTail>,
}

async fn fetch_proposal_batch(
    ctx: GenerationContext<'_>,
    pass: ProviderPass,
    mut job: ProposalFetch<'_>,
) -> Result<Option<(usize, Duration, Option<GoogleBatch>)>, &'static str> {
    let started = Instant::now();
    if let Some(identity) = job.cached_entry {
        if identity
            .editions
            .first()
            .is_none_or(|e| e.book.source != pass.name)
        {
            return Ok(None);
        }
        return Ok(Some((
            job.index,
            started.elapsed(),
            Some(GoogleBatch::complete(identity.editions.clone())),
        )));
    }
    let is_google = pass.provider == RecommendationSource::GoogleBooks;
    let google_enabled = ctx.state.book_source.google_available();
    if is_google && !google_enabled {
        return Ok(None);
    }
    let mut batch = GoogleBatch::complete(Vec::new());
    // A corrected name may already match the initial details.
    // ISBN lookups still require matching search metadata.
    let probe_only = is_google
        && job.search.prefetched.as_ref().is_some_and(|probe| {
            ctx.lookup == LookupMode::CrossCheck
                || (!job.resolution.has_isbn()
                    && has_native_match(
                        probe,
                        &job.resolution.proposal,
                        &ctx.source.language,
                        ctx.local,
                        false,
                    ))
        });
    let mut queries = if pass.resume {
        let mut rest = std::mem::take(&mut job.search.deferred);
        if job.remaining.is_some() {
            rest.insert(0, job.proposal.query()?);
        }
        rest
    } else if probe_only {
        vec![job.proposal.query()?]
    } else if is_google || !google_enabled {
        let target = if job.proposal.translation_lookup {
            &job.resolution.proposal
        } else {
            job.proposal
        };
        lookup_queries(job.resolution, target, is_google)?
    } else {
        vec![job.resolution.query()?]
    };
    if is_google && !pass.resume && job.stage_variants && queries.len() > 1 {
        job.search.deferred = queries.split_off(1);
    }
    let deadline = job.ol_deadline.unwrap_or_else(|| {
        tokio::time::Instant::now()
            + if is_google {
                job.search.budget
            } else {
                Duration::from_secs(10)
            }
    });
    if job.ol_deadline.is_some() && tokio::time::Instant::now() >= deadline {
        trace::record(
            "open_library_skipped",
            json!({"proposal_index":job.index,"reason":"supplemental_budget"}),
        );
        return Ok(None);
    }
    for (variant, query) in queries.into_iter().enumerate() {
        if is_google
            && job.remaining.is_none()
            && job.search.prefetched.is_some()
            && google_query_key(&query) == google_query_key(&job.proposal.query()?)
        {
            batch = job
                .search
                .prefetched
                .take()
                .expect("prefetched Google candidates");
        } else {
            trace::record(
                "source_query",
                json!({"provider":pass.name,"proposal_index":job.index,"query":query,"variant":variant,"continuation":pass.resume}),
            );
            let fetched = tokio::time::timeout_at(deadline, async {
                if let Some(tail) = job.remaining.take() {
                    ctx.state
                        .book_source
                        .remaining_google_details(tail)
                        .await
                        .map(GoogleBatch::complete)
                } else if is_google {
                    let original = job.proposal.original_work();
                    let expected = original
                        .as_ref()
                        .filter(|o| o.query().as_deref() == Ok(query.as_str()))
                        .unwrap_or(&job.resolution.proposal);
                    google_candidates(ctx.state, &query, expected, &ctx.source.language, ctx.local)
                        .await
                } else {
                    ctx.state
                        .book_source
                        .search_recommendations(pass.provider, &query)
                        .await
                        .map(GoogleBatch::complete)
                }
            })
            .await;
            batch = match fetched {
                Ok(Ok(books)) => books,
                Err(_) if job.ol_deadline.is_some() => {
                    trace::record(
                        "open_library_skipped",
                        json!({"proposal_index":job.index,"reason":"supplemental_budget"}),
                    );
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
                        json!({"provider":pass.name,"class":class,"duration_ms":started.elapsed().as_millis()}),
                    );
                    save_verification(
                        ctx.state,
                        ctx.source,
                        job.proposal,
                        VerificationStatus::SourceFailed,
                        Some(job.resolution),
                        &[],
                    )
                    .await;
                    return Ok(Some((job.index, started.elapsed(), None)));
                }
            };
        }
        if batch.books.iter().any(|e| {
            e.book.source == pass.name
                && !e.book.source_id.trim().is_empty()
                && job.resolution.plausible(&e.book, job.proposal)
                && e.book
                    .language
                    .as_deref()
                    .is_some_and(|l| language_matches(l, &ctx.source.language))
        }) {
            job.search.deferred.clear();
            break;
        }
    }
    job.search.budget = deadline.saturating_duration_since(tokio::time::Instant::now());
    Ok(Some((job.index, started.elapsed(), Some(batch))))
}

async fn fetch_provider_batch(
    ext: &mut ExternalState<'_>,
    pass: ProviderPass,
) -> Result<Vec<(usize, Duration, Option<GoogleBatch>)>, &'static str> {
    let mut jobs = Vec::new();
    let ol_deadline = supplemental_deadline(
        pass.provider,
        !ext.external_results.is_empty() || ext.ctx.catalog_picked.load(Ordering::Relaxed),
        ext.ctx.state.book_source.google_available()
            && ext.failed_sources.len() < ext.proposals.len(),
    );
    let skip_fallback = (pass.resume || pass.provider == RecommendationSource::OpenLibrary)
        && enough_google_books(&ext.external_results, &ext.ctx.source.language);
    for (index, (proposal, search)) in ext.proposals.iter().zip(&mut ext.searches).enumerate() {
        if ext.accepted.contains(&index)
            || (pass.provider == RecommendationSource::GoogleBooks
                && ext.failed_sources.contains(&index))
        {
            continue;
        }
        if pass.resume
            && skip_fallback
            && (!search.deferred.is_empty() || ext.pending[index].is_some())
        {
            trace::record(
                "google_continuation_skipped",
                json!({"proposal_index":index, "reason":"enough_google_books"}),
            );
        }
        if pass.resume && (skip_fallback || ext.confirmed_google.contains(&index)) {
            continue;
        }
        if pass.provider == RecommendationSource::OpenLibrary
            && ext.confirmed_google.contains(&index)
        {
            trace::record(
                "open_library_skipped",
                json!({"proposal_index":index,"reason":"google_identity_confirmed"}),
            );
            continue;
        }
        if skip_fallback && ext.cached[index].is_none() {
            trace::record(
                "open_library_skipped",
                json!({"proposal_index":index,"reason":"enough_google_books"}),
            );
            continue;
        }
        let Some(resolution) = &ext.resolved[index] else {
            continue;
        };
        let remaining = ext.pending[index].take();
        if pass.resume && remaining.is_none() && search.deferred.is_empty() {
            continue;
        }
        let job = ProposalFetch {
            index,
            proposal,
            resolution,
            cached_entry: ext.cached[index].as_ref(),
            search,
            stage_variants: ext.nominated_count > GOOGLE_NATIVE_TARGET,
            ol_deadline,
            remaining,
        };
        jobs.push(trace::PROPOSAL_INDEX.scope(index, fetch_proposal_batch(ext.ctx, pass, job)));
    }
    let outcomes = stream::iter(jobs)
        .buffer_unordered(SEARCH_CONCURRENCY)
        .try_collect::<Vec<_>>()
        .await?;
    let mut outcomes = outcomes.into_iter().flatten().collect::<Vec<_>>();
    outcomes.sort_by_key(|(index, _, _)| *index);
    Ok(outcomes)
}

async fn assess_external_provider(
    ext: &mut ExternalState<'_>,
    pass: ProviderPass,
) -> Result<(), &'static str> {
    let outcomes = fetch_provider_batch(ext, pass).await?;
    let mut review = std::mem::take(&mut ext.carried);
    for (index, duration, books) in outcomes {
        let Some(batch) = books else {
            ext.failed_sources.insert(index);
            continue;
        };
        let proposal = &ext.proposals[index];
        ext.pending[index] = batch.tail;
        let books = batch.books;
        let resolution = ext.resolved[index].as_ref().ok_or(INVALID_OUTPUT)?;
        if trace::enabled() {
            trace::record(
                "source_result",
                json!({"provider":pass.name,"proposal_index":index,"cached":ext.cached[index].is_some(),"duration_ms":duration.as_millis(),"candidates":books.iter().map(|e|json!({"title":e.book.title,"authors":e.book.authors,"language":e.book.language,"source_id":e.book.source_id,"identity_match":resolution.matches(&e.book),"identity_review":!resolution.matches(&e.book) && resolution.plausible(&e.book,proposal),"language_allowed":e.book.language.as_deref().is_some_and(|l|language_matches(l,&ext.ctx.source.language))})).collect::<Vec<_>>()}),
            );
        }
        let books = books
            .into_iter()
            .filter(|edition| resolution.plausible(&edition.book, proposal))
            .collect();
        for mut candidate in external_candidates(
            books,
            pass.category,
            ext.ctx.local,
            &ext.ctx.source.language,
        ) {
            if ext
                .external_results
                .iter()
                .any(|(_, book)| shares_edition(&candidate.editions, &book.editions))
            {
                ext.accepted.insert(index);
                continue;
            }
            candidate.identity_review = candidate
                .source_editions
                .iter()
                .any(|e| !resolution.matches(&e.book));
            if proposal.translation_lookup
                && (!candidate.editions[0].is_native(&ext.ctx.source.language)
                    || teacher_translation(proposal, &candidate, ext.ctx.local).is_none())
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
        return Ok(());
    }
    // Different editions of one nomination cannot satisfy the early stop alone.
    if pass.provider == RecommendationSource::GoogleBooks
        && !pass.resume
        && ext.searches.iter().any(|s| !s.deferred.is_empty())
        && review
            .iter()
            .all(|(index, _)| ext.pending[*index].is_none())
        && review
            .iter()
            .filter(|(owner, c)| {
                *owner < ext.nominated_count
                    && has_native_edition(&c.editions, &ext.ctx.source.language)
            })
            .map(|(owner, _)| *owner)
            .collect::<HashSet<_>>()
            .len()
            < GOOGLE_NATIVE_TARGET
    {
        trace::record("google_review_deferred", json!({"candidates":review.len()}));
        ext.carried = review;
        return Ok(());
    }
    review.sort_by_key(|(index, _)| *index);
    let (owners, candidates): (Vec<_>, Vec<_>) = review.into_iter().unzip();
    let evaluation = trace::stage("external_selection");
    let (additional, unexpected, verified) = choose(
        ext.ctx.state,
        ext.ctx.source,
        ext.ctx.turns,
        &candidates,
        true,
    )
    .await?;
    drop(evaluation);
    if unexpected.error.is_some() || !unexpected.proposals.is_empty() {
        return Err(INVALID_OUTPUT);
    }
    for selected in verified {
        let owner = owners[selected];
        if pass.provider == RecommendationSource::GoogleBooks {
            ext.confirmed_google.insert(owner);
        }
        if !ext.known.contains(&owner)
            && let Some(resolution) = ext.resolved[owner].as_ref()
            && !(ext.ctx.lookup == LookupMode::BraveFirst
                && ext.ctx.state.book_web_search.is_some()
                && resolution.evidence.is_none())
            && let Err(error) = knowledge::remember(
                &ext.ctx.state.pool,
                &ext.ctx.source.language,
                &ext.proposals[owner],
                resolution,
                &candidates[selected].source_editions,
            )
            .await
        {
            tracing::warn!(class=%crate::error::db_error_class(&error),"external book knowledge write failed");
        }
        if let Some(digests) = &ext.ctx.state.config.book_digests {
            digests.schedule_external(&ext.ctx.state.pool, &candidates[selected].source_editions);
        }
        if ext.cached[owner].is_none() {
            save_verification(
                ext.ctx.state,
                ext.ctx.source,
                &ext.proposals[owner],
                VerificationStatus::Confirmed,
                ext.resolved[owner].as_ref(),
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
        let (state, source, local, lookup) =
            (ext.ctx.state, ext.ctx.source, ext.ctx.local, ext.ctx.lookup);
        let (proposals, resolved) = (ext.proposals, ext.resolved);
        if book.model_confirmed_translation && has_native_edition(&book.editions, &source.language)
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
                && let Err(error) = knowledge::remember_translation(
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
        ext.accepted.insert(owner);
        if !ext
            .external_results
            .iter()
            .any(|(_, other)| shares_edition(&book.editions, &other.editions))
        {
            ext.external_results.push((owner, book));
        }
    }
    Ok(())
}

async fn external_books(
    ctx: &GenerationContext<'_>,
    nominations: Nominations,
    suggested: Vec<Proposal>,
) -> Result<(Vec<Recommendation>, Option<&'static str>), &'static str> {
    let (local, source) = (ctx.local, ctx.source);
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
    let (mut cached, known) = lookup_cached_identities(ctx, &mut proposals, suggested).await;
    trace::register_proposals(proposals.len());
    let mut precheck = run_precheck_and_web_search(ctx, &proposals, &cached).await?;
    let resolved =
        resolve_web_verifications(ctx, &proposals, &mut cached, &known, &mut precheck).await?;

    let mut ext = ExternalState {
        ctx: *ctx,
        proposals: &proposals,
        cached: &cached,
        known: &known,
        resolved: &resolved,
        nominated_count,
        carried: Vec::new(),
        searches: precheck
            .google
            .into_iter()
            .map(|prefetched| GoogleSearch {
                prefetched,
                deferred: Vec::new(),
                budget: Duration::from_secs(10),
            })
            .collect(),
        pending: vec![None; proposals.len()],
        failed_sources: precheck.failed_sources,
        accepted: HashSet::new(),
        confirmed_google: HashSet::new(),
        external_results: Vec::new(),
    };
    // Preserve per-proposal Google-first semantics, but assess each source's candidates
    // together. A confirmed identity can still be irrelevant to this discussion.
    // Keep Google continuation independent of the cross-provider fallback.
    for pass in [
        ProviderPass {
            provider: RecommendationSource::GoogleBooks,
            category: RecommendationCategory::GoogleBooks,
            name: "Google Books",
            resume: false,
        },
        ProviderPass {
            provider: RecommendationSource::GoogleBooks,
            category: RecommendationCategory::GoogleBooks,
            name: "Google Books",
            resume: true,
        },
        ProviderPass {
            provider: RecommendationSource::OpenLibrary,
            category: RecommendationCategory::OpenLibrary,
            name: "Open Library",
            resume: false,
        },
    ] {
        assess_external_provider(&mut ext, pass).await?;
    }
    drop(external_lookup);
    ext.external_results.sort_by_key(|(index, _)| *index);
    Ok((
        ext.external_results
            .into_iter()
            .map(|(_, book)| book)
            .collect(),
        nominations
            .error
            .or((!ext.failed_sources.is_empty()).then_some(SOURCE_FAILED)),
    ))
}

async fn write_invitations(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    books: &mut [Recommendation],
) -> Result<(), &'static str> {
    if books.is_empty() {
        return Ok(());
    }
    // Batch-local IDs can collide and ranking changes their order. Resolve
    // content requests from the retained books, using final IDs only.
    let mut candidates = writing_candidates(books);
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
        let added = content::supplement(state, &source.language, &mut candidates, &indices).await;
        trace::record("content_supplement_done", json!({"added":added}));
    }
    let _writing = trace::stage("writing");
    let req = writing_request(&json!(discussion(source, turns)), &candidates)?;
    record_sizes(&req.input);
    trace::record(
        "ai_request",
        json!({"phase":"writing","candidate_count":books.len(),"dialogue_included":true,"input_bytes":req.input.to_string().len()}),
    );
    apply_writing(books, complete(state, source, req).await?)
}

pub(in crate::books::recommendations) async fn generate(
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
        let suggested = super::super::embedding::filter(state, source, turns, candidates).await;
        (candidates.as_slice(), suggested)
    }
    .shared();
    let catalog_picked = AtomicBool::new(false);
    let run_external = |(local, suggested), nominations| {
        let ctx = GenerationContext {
            state,
            source,
            turns,
            local,
            lookup,
            catalog_picked: &catalog_picked,
        };
        async move { external_books(&ctx, nominations, suggested).await }
    };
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
            run_external(shortlist.clone().await, nominations).await
        };
        let ((books, _, _), external) = tokio::try_join!(catalog, lookup)?;
        (books, external)
    } else {
        let (books, mut nominations, _) = catalog.await?;
        if mode.separate() {
            nominations = independent_proposals(state, source, turns).await;
        }
        (books, run_external(shortlist.await, nominations).await?)
    };
    if results.is_empty()
        && external.is_empty()
        && let Some(code) = failure
    {
        return Err(code);
    }
    results.extend(external);
    let mut books = finalize(results, &source.language);
    write_invitations(state, source, turns, &mut books).await?;
    Ok(books)
}

fn verification_key<'a>(
    state: &AppState,
    source: &'a Source,
    proposal: &'a Proposal,
) -> VerificationKey<'a> {
    VerificationKey {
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
            RULES_VERSION
        },
        web_verified: state.book_web_search.is_some()
            && state.config.book_lookup_mode == LookupMode::BraveFirst,
    }
}

async fn save_verification(
    state: &AppState,
    source: &Source,
    proposal: &Proposal,
    status: VerificationStatus,
    resolution: Option<&Resolution>,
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
        && matches!(status, VerificationStatus::Confirmed)
    {
        return;
    }
    let name = resolution
        .filter(|_| !web_bypassed || state.config.book_lookup_mode == LookupMode::GoogleFirst)
        .map(Resolution::shared_name);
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
mod tests;
