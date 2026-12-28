mod candidates;
mod matching;
mod pipeline;
mod prompts;

#[cfg(test)]
pub(super) use candidates::external_candidates;
#[doc(hidden)]
pub use candidates::{Candidate, finalize, writing_candidates};
#[doc(hidden)]
pub use matching::{
    Proposal, abbreviated_author, author_matches, lookup_queries, possible_search_title,
    title_matches,
};
pub(super) use matching::{
    derivative, language_codes, language_matches, normalized, translated_candidate,
};
pub(super) use pipeline::generate;
#[doc(hidden)]
pub use prompts::{
    Choices, Invitation, Nominations, Phase, Written, apply_writing, make_request, materialize,
    passages, use_passages, writing_request,
};

pub(super) const MAX_RECOMMENDATIONS: usize = 5;
pub(super) const SEARCH_CONCURRENCY: usize = 3;
#[doc(hidden)]
pub const MAX_INPUT_BYTES: usize = 48_000;

pub(super) const AI_FAILED: &str = "recommendation_ai_failed";
#[doc(hidden)]
pub const INVALID_OUTPUT: &str = "recommendation_invalid_output";
pub(super) const SOURCE_FAILED: &str = "book_source_unavailable";
