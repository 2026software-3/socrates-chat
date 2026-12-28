//! Multi-stage recommendation pipeline: catalog selection, external verification, and writing.
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use futures_util::{StreamExt, TryStreamExt, stream};
use serde_json::json;
use tokio::time::timeout;

use crate::{
    AppState,
    ai::{ChatTurn, StructuredRequest},
    books::{
        collapse_lower,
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
    verification::{self, Outcome as VerificationOutcome, Resolution},
};
use super::{
    INVALID_OUTPUT, SEARCH_CONCURRENCY, SOURCE_FAILED,
    candidates::{Candidate, external_candidates, finalize, shares_edition, writing_candidates},
    matching::{Proposal, language_matches, lookup_queries},
    prompts::{
        Choices, Phase, apply_writing, discussion, make_request, materialize, writing_request,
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
    if trace::enabled() {
        trace::record(
            "ai_request",
            json!({"phase":req.input["phase"],"language":source.language,
                "content_search_complete":content_complete,"content_search_available":req.input["content_search_available"],
                "dialogue_included":!req.input["context"]["dialogue"].is_null(),"candidates":candidates.iter().enumerate().map(|(id,c)|json!({"id":id,"teacher_recommended":c.teacher_recommended,"proposal":c.proposal,"editions":c.editions.iter().map(trace::edition).collect::<Vec<_>>()})).collect::<Vec<_>>()}),
        );
    }
    complete(state, source, req).await
}

async fn choose(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &[Candidate],
    external: bool,
) -> Result<(Vec<Recommendation>, Vec<Proposal>, Vec<usize>), &'static str> {
    let mut candidates = candidates.to_vec();
    content::load(&state.pool, &source.language, &mut candidates).await;
    if !external && let Some(digests) = &state.config.book_digests {
        digests.load(&state.pool, &mut candidates).await;
    }
    let phase = if external {
        Phase::External
    } else {
        Phase::Catalog
    };
    let mut choices = complete_choices(state, source, turns, &candidates, phase, false).await?;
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
    let raw_pick_count = choices.picks.len();
    let result = materialize(choices, &candidates)
        .inspect_err(|code| trace::record("ai_error", json!({"class":code})))?;
    if trace::enabled() {
        trace::record(
            "ai_selection",
            json!({"verified_ids":verified,"picked_ids":picked_ids,"raw_pick_count":raw_pick_count,"accepted_count":result.0.len(),"proposals":result.1,"books":trace::books(&result.0)}),
        );
    }
    Ok((result.0, result.1, verified))
}

fn has_native_match(
    batch: &GoogleBatch,
    expected: &Proposal,
    language: &str,
    local: &[Candidate],
) -> bool {
    batch.books.iter().any(|e| {
        expected.matches(&e.book)
            && Edition::from_external(e.book.clone(), RecommendationCategory::GoogleBooks)
                .is_some_and(|edition| {
                    edition.is_native(language)
                        && !local
                            .iter()
                            .any(|c| shares_edition(std::slice::from_ref(&edition), &c.editions))
                })
    })
}

// Only a full author and title match in the requested language can postpone
// the last three details. A weaker match or a copy already in the catalog
// must not hide a usable edition later in the same Google search.
async fn google_candidates(
    state: &AppState,
    query: &str,
    expected: &Proposal,
    language: &str,
    local: &[Candidate],
) -> Result<GoogleBatch, BookSourceError> {
    let mut batch = state.book_source.first_google_batch(query).await?;
    if batch.tail.is_none() {
        return Ok(batch);
    }
    let strong = has_native_match(&batch, expected, language, local);
    if !strong && let Some(tail) = batch.tail.take() {
        batch
            .books
            .extend(state.book_source.remaining_google_details(tail).await?);
    }
    Ok(batch)
}

#[derive(Clone, Copy)]
struct GenerationContext<'a> {
    state: &'a AppState,
    source: &'a Source,
    turns: &'a [ChatTurn],
    local: &'a [Candidate],
    lookup: LookupMode,
}

async fn collect_proposals(
    ctx: &GenerationContext<'_>,
    mode: ProposalMode,
) -> Result<(Vec<Recommendation>, Vec<Proposal>), &'static str> {
    let (results, mut proposals, _) =
        choose(ctx.state, ctx.source, ctx.turns, ctx.local, false).await?;
    if mode.separate() {
        let extra = complete_choices(
            ctx.state,
            ctx.source,
            ctx.turns,
            &[],
            Phase::Proposals,
            true,
        )
        .await?;
        if !extra.content_requests.is_empty()
            || !extra.picks.is_empty()
            || !extra.verified_ids.is_empty()
        {
            return Err(INVALID_OUTPUT);
        }
        proposals = materialize(extra, &[])?.1;
        trace::record("independent_proposals", json!({"proposals":proposals}));
    }
    let mut searched = HashSet::new();
    let proposals = proposals
        .into_iter()
        .filter(|proposal| {
            searched.insert(hanconv::t2s(collapse_lower(
                &proposal.query().expect("validated proposal"),
            )))
        })
        .collect();
    Ok((results, proposals))
}

async fn lookup_cached_identities(
    ctx: &GenerationContext<'_>,
    proposals: &[Proposal],
) -> (Vec<Option<Identity>>, HashSet<usize>) {
    let mut cached = Vec::with_capacity(proposals.len());
    let mut known = HashSet::new();
    for (index, proposal) in proposals.iter().enumerate() {
        match knowledge::find(&ctx.state.pool, &ctx.source.language, proposal).await {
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
        let found = if matches!(ctx.lookup, LookupMode::BraveFirst | LookupMode::GoogleFirst)
            && ctx.state.config.book_verification_cache_ttl.is_some()
        {
            crate::books::verifications::find(
                &ctx.state.pool,
                &verification_key(ctx.state, ctx.source, proposal),
            )
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(class = %crate::error::db_error_class(&error), "shared book verification read failed");
                None
            })
        } else {
            None
        };
        cached.push(found);
    }
    (cached, known)
}

struct PrecheckOutcome {
    google: Vec<Option<GoogleBatch>>,
    sufficient: Vec<bool>,
    failed_sources: HashSet<usize>,
}

async fn run_google_precheck(
    ctx: &GenerationContext<'_>,
    proposals: &[Proposal],
    cached: &[Option<Identity>],
) -> Result<PrecheckOutcome, &'static str> {
    let mut outcome = PrecheckOutcome {
        google: vec![None; proposals.len()],
        sufficient: vec![false; proposals.len()],
        failed_sources: HashSet::new(),
    };
    if !matches!(ctx.lookup, LookupMode::GoogleFirst | LookupMode::CrossCheck)
        || ctx.state.book_web_search.is_none()
        || !ctx.state.book_source.google_available()
    {
        return Ok(outcome);
    }
    let mut jobs = Vec::new();
    for (index, proposal) in proposals.iter().enumerate() {
        if cached[index].is_some() {
            continue;
        }
        let query = proposal.query()?;
        trace::record("google_precheck", json!({"proposal_index":index}));
        let ctx = *ctx;
        jobs.push(async move {
            let probe = timeout(Duration::from_secs(10), async {
                if ctx.lookup == LookupMode::CrossCheck {
                    ctx.state
                        .book_source
                        .search_recommendations(RecommendationSource::GoogleBooks, &query)
                        .await
                        .map(GoogleBatch::complete)
                } else {
                    google_candidates(ctx.state, &query, proposal, &ctx.source.language, ctx.local)
                        .await
                }
            })
            .await;
            (index, probe)
        });
    }
    let probes = stream::iter(jobs)
        .buffered(SEARCH_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
    for (index, probe) in probes {
        let proposal = &proposals[index];
        let Ok(Ok(batch)) = probe else {
            outcome.failed_sources.insert(index);
            trace::record(
                "source_error",
                json!({"provider":"Google Books","proposal_index":index,"class":if probe.is_err(){"timeout"}else{"provider_failure"}}),
            );
            continue;
        };
        let books = &batch.books;
        outcome.sufficient[index] = ctx.lookup == LookupMode::GoogleFirst
            && books.iter().any(|e| {
                proposal.matches(&e.book)
                    && e.book
                        .language
                        .as_deref()
                        .is_some_and(|l| language_matches(l, &ctx.source.language))
            });
        trace::record(
            "google_precheck_result",
            json!({"proposal_index":index,"count":books.len(),"skip_web":outcome.sufficient[index]}),
        );
        outcome.google[index] = Some(batch);
    }
    Ok(outcome)
}

async fn resolve_web_verifications(
    ctx: &GenerationContext<'_>,
    proposals: &[Proposal],
    cached: &mut [Option<Identity>],
    known: &HashSet<usize>,
    precheck: &PrecheckOutcome,
) -> Result<Vec<Option<Resolution>>, &'static str> {
    let (indices, missing): (Vec<_>, Vec<_>) = proposals
        .iter()
        .zip(cached.iter())
        .enumerate()
        .filter(|(i, (_, hit))| {
            hit.is_none() && !precheck.sufficient[*i] && !precheck.failed_sources.contains(i)
        })
        .map(|(i, (p, _))| (i, p.clone()))
        .unzip();
    let mut fresh = match verification::resolve(ctx.state, ctx.source, &missing, &indices).await {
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
    google: Vec<Option<GoogleBatch>>,
    pending: Vec<Option<GoogleTail>>,
    failed_sources: HashSet<usize>,
    accepted: HashSet<usize>,
    external_results: Vec<(usize, Recommendation)>,
}

struct ProposalFetch<'a> {
    index: usize,
    proposal: &'a Proposal,
    resolution: &'a Resolution,
    cached_entry: Option<&'a Identity>,
    prefetched: Option<GoogleBatch>,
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
        && job.prefetched.as_ref().is_some_and(|probe| {
            ctx.lookup == LookupMode::CrossCheck
                || (!job.resolution.has_isbn()
                    && has_native_match(
                        probe,
                        &job.resolution.proposal,
                        &ctx.source.language,
                        ctx.local,
                    ))
        });
    let queries = if pass.resume || probe_only {
        vec![job.proposal.query()?]
    } else if is_google || !google_enabled {
        lookup_queries(job.resolution, job.proposal, is_google)?
    } else {
        vec![job.resolution.query()?]
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    for (variant, query) in queries.into_iter().enumerate() {
        if is_google
            && job.prefetched.is_some()
            && hanconv::t2s(collapse_lower(&query))
                == hanconv::t2s(collapse_lower(&job.proposal.query()?))
        {
            batch = job.prefetched.take().expect("prefetched Google candidates");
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
                    google_candidates(
                        ctx.state,
                        &query,
                        &job.resolution.proposal,
                        &ctx.source.language,
                        ctx.local,
                    )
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
            break;
        }
    }
    Ok(Some((job.index, started.elapsed(), Some(batch))))
}

async fn fetch_provider_batch(
    ext: &mut ExternalState<'_>,
    pass: ProviderPass,
) -> Result<Vec<(usize, Duration, Option<GoogleBatch>)>, &'static str> {
    let mut jobs = Vec::new();
    for (index, proposal) in ext.proposals.iter().enumerate() {
        if ext.accepted.contains(&index) || ext.failed_sources.contains(&index) {
            continue;
        }
        let Some(resolution) = &ext.resolved[index] else {
            continue;
        };
        let remaining = ext.pending[index].take();
        if pass.resume && remaining.is_none() {
            continue;
        }
        let job = ProposalFetch {
            index,
            proposal,
            resolution,
            cached_entry: ext.cached[index].as_ref(),
            prefetched: ext.google[index].take(),
            remaining,
        };
        jobs.push(fetch_proposal_batch(ext.ctx, pass, job));
    }
    let outcomes = stream::iter(jobs)
        .buffered(SEARCH_CONCURRENCY)
        .try_collect::<Vec<_>>()
        .await?;
    Ok(outcomes.into_iter().flatten().collect())
}

async fn assess_external_provider(
    ext: &mut ExternalState<'_>,
    pass: ProviderPass,
) -> Result<(), &'static str> {
    let outcomes = fetch_provider_batch(ext, pass).await?;
    let mut owners = Vec::new();
    let mut candidates = Vec::new();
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
        return Ok(());
    }
    let (additional, unexpected, verified) = choose(
        ext.ctx.state,
        ext.ctx.source,
        ext.ctx.turns,
        &candidates,
        true,
    )
    .await?;
    if !unexpected.is_empty() {
        return Err(INVALID_OUTPUT);
    }
    for selected in verified {
        let owner = owners[selected];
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
    for book in additional {
        let selected = candidates
            .iter()
            .position(|candidate| shares_edition(&candidate.editions, &book.editions))
            .ok_or(INVALID_OUTPUT)?;
        let owner = owners[selected];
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

async fn write_invitations(
    ctx: &GenerationContext<'_>,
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
        trace::record(
            "content_supplement_request",
            json!({"phase":"writing","candidate_ids":indices}),
        );
        let added =
            content::supplement(ctx.state, &ctx.source.language, &mut candidates, &indices).await;
        trace::record("content_supplement_done", json!({"added":added}));
    }
    let req = writing_request(&json!(discussion(ctx.source, ctx.turns)), &candidates)?;
    trace::record(
        "ai_request",
        json!({"phase":"writing","candidate_count":books.len(),"dialogue_included":true,"input_bytes":req.input.to_string().len()}),
    );
    apply_writing(books, complete(ctx.state, ctx.source, req).await?)
}

pub(in crate::books::recommendations) async fn generate(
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
    let ctx = GenerationContext {
        state,
        source,
        turns,
        local,
        lookup,
    };
    let (mut results, proposals) = collect_proposals(&ctx, mode).await?;
    let (mut cached, known) = lookup_cached_identities(&ctx, &proposals).await;
    let precheck = run_google_precheck(&ctx, &proposals, &cached).await?;
    let resolved =
        resolve_web_verifications(&ctx, &proposals, &mut cached, &known, &precheck).await?;

    let mut ext = ExternalState {
        ctx,
        proposals: &proposals,
        cached: &cached,
        known: &known,
        resolved: &resolved,
        google: precheck.google,
        pending: vec![None; proposals.len()],
        failed_sources: precheck.failed_sources,
        accepted: HashSet::new(),
        external_results: Vec::new(),
    };
    // Preserve per-proposal Google-first semantics, but assess each source's candidates
    // together. Only books with no accepted Google candidate reach Open Library.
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
    if !ext.failed_sources.is_empty() && results.is_empty() && ext.external_results.is_empty() {
        return Err(SOURCE_FAILED);
    }
    ext.external_results.sort_by_key(|(index, _)| *index);
    results.extend(ext.external_results.into_iter().map(|(_, book)| book));
    let mut books = finalize(results, &source.language);
    write_invitations(&ctx, &mut books).await?;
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
        rules_version: if state.config.book_lookup_mode == LookupMode::GoogleFirst
            && state.book_web_search.is_some()
        {
            "book-recommendations-v23-google-first"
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
