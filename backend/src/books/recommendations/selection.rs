mod candidates;
mod matching;
mod pipeline;
mod prompts;

pub(super) use candidates::Candidate;
#[cfg(test)]
pub(super) use candidates::external_candidates;
pub(in crate::books) use matching::possible_search_title;
pub(super) use matching::{
    Proposal, abbreviated_author, derivative, language_codes, language_matches, normalized,
    title_matches, translated_candidate,
};
pub(super) use pipeline::generate;

pub(super) const MAX_RECOMMENDATIONS: usize = 5;
pub(super) const SEARCH_CONCURRENCY: usize = 3;
const MAX_INPUT_BYTES: usize = 48_000;

pub(super) const AI_FAILED: &str = "recommendation_ai_failed";
pub(super) const INVALID_OUTPUT: &str = "recommendation_invalid_output";
pub(super) const SOURCE_FAILED: &str = "book_source_unavailable";

#[cfg(test)]
use {
    super::{Edition, ProposalMode, RecommendationCategory, store::Source},
    crate::ai::{ChatRole, ChatTurn, StructuredRequest},
    candidates::{finalize, writing_candidates},
    matching::{author_matches, lookup_queries},
    prompts::{
        Choices, Invitation, Nominations, PROMPT, Phase, Written, apply_writing, make_request,
        materialize, passages, use_passages, writing_request,
    },
    serde_json::{Value, json},
    tokio::time::timeout,
    uuid::Uuid,
};

#[cfg(test)]
#[path = "evaluation.rs"]
mod evaluation;
