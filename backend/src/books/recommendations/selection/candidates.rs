//! Candidate construction, edition deduplication, language prioritization, and ranking.
use serde_json::{Value, json};
use uuid::Uuid;

use crate::books::{
    sources::{BookCandidate, RecommendationEdition, isbn13},
    store::BookWork,
    web_search::WebBookPage,
};

use super::super::{Edition, Recommendation, RecommendationCategory, trace};
use super::{
    MAX_RECOMMENDATIONS,
    matching::{Proposal, book_key, language_matches, native_language_matches},
};

impl Edition {
    pub(super) fn matches(&self, language: &str) -> bool {
        self.language
            .as_deref()
            .is_some_and(|value| language_matches(value, language))
    }

    pub(super) fn is_native(&self, language: &str) -> bool {
        self.language
            .as_deref()
            .is_some_and(|value| native_language_matches(value, language))
    }
}

#[derive(Clone)]
pub(in crate::books::recommendations) struct Candidate {
    pub(in crate::books::recommendations) work_id: Option<Uuid>,
    pub(in crate::books::recommendations) category: RecommendationCategory,
    pub(in crate::books::recommendations) teacher_recommended: bool,
    pub(in crate::books::recommendations) editions: Vec<Edition>,
    pub(super) identity_review: bool,
    pub(super) proposal: Option<Proposal>,
    pub(super) verification: Option<Value>,
    pub(super) source_editions: Vec<RecommendationEdition>,
    pub(in crate::books::recommendations) web_content: Vec<WebBookPage>,
}

impl Candidate {
    pub(in crate::books::recommendations) fn priority(&self, language: &str) -> (bool, bool) {
        (
            !has_native_edition(&self.editions, language),
            !self.teacher_recommended,
        )
    }

    pub(in crate::books::recommendations) fn from_work(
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

pub(super) fn has_native_edition(editions: &[Edition], language: &str) -> bool {
    editions.iter().any(|edition| edition.is_native(language))
}

fn prefer_native_editions(editions: &mut Vec<Edition>, language: &str) {
    if has_native_edition(editions, language) {
        editions.retain(|edition| edition.is_native(language));
    }
}

pub(super) fn finalize(mut books: Vec<Recommendation>, language: &str) -> Vec<Recommendation> {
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
        let bonus = if book.teacher_recommended || book.translation_bonus {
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

pub(super) fn shares_edition(first: &[Edition], second: &[Edition]) -> bool {
    first
        .iter()
        .any(|edition| second.iter().any(|other| same_edition(edition, other)))
}

pub(in crate::books::recommendations) fn external_candidates(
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

// The original metadata remains available even after the synopsis is condensed.
pub(super) fn displayed_source(candidate: &Candidate) -> Option<&BookCandidate> {
    let reference = candidate.editions.first()?.external_sources.first()?;
    candidate
        .source_editions
        .iter()
        .map(|e| &e.book)
        .find(|b| b.source == reference.source && b.source_id == reference.source_id)
}

pub(super) fn source_mentions_title(candidate: &Candidate, title: &str) -> bool {
    title.chars().count() >= 4
        && displayed_source(candidate)
            .and_then(|e| e.description.as_deref())
            .is_some_and(|d| book_key(d).contains(title))
}

pub(super) fn writing_candidates(books: &[Recommendation]) -> Vec<Candidate> {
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
        })
        .collect()
}
