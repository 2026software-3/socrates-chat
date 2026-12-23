//! Durable public edition evidence. Never reuse a previous student's selection.
use super::{selection::Proposal, verification::Resolution};
use crate::books::{sources::RecommendationEdition, verifications::Identity};
use sqlx::{PgPool, types::Json};

fn keys(proposal: &Proposal) -> (String, String) {
    // Keep punctuation and subtitles that distinguish different editions or authors.
    let normalize = |s: &str| {
        hanconv::t2s(s)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let title = proposal.title.trim();
    let title = title
        .strip_prefix('《')
        .and_then(|s| s.strip_suffix('》'))
        .unwrap_or(title);
    (normalize(title), normalize(&proposal.author))
}

pub(super) async fn find(
    pool: &PgPool,
    language: &str,
    proposal: &Proposal,
) -> Result<Option<Identity>, sqlx::Error> {
    let (title, author) = keys(proposal);
    let mut rows = sqlx::query_as::<_, Identity>(
        "SELECT DISTINCT name, editions FROM external_book_knowledge
         WHERE NOT conflicted AND language=$3 AND ((title_key=$1 AND author_key=$2)
             OR (verified_title_key=$1 AND verified_author_key=$2))
         LIMIT 2",
    )
    .bind(title)
    .bind(author)
    .bind(language)
    .fetch_all(pool)
    .await?;
    // Ambiguous corrected names need a fresh lookup.
    if rows.len() != 1 {
        return Ok(None);
    }
    Ok(rows.pop().filter(|entry| {
        let resolution = Resolution::from_shared(&entry.name);
        resolution.proposal.query().is_ok()
            && entry.editions.iter().any(|e| {
                matches!(e.book.source.as_str(), "Google Books" | "Open Library")
                    && !e.book.source_id.trim().is_empty()
                    && resolution.plausible(&e.book, proposal)
                    && e.book
                        .language
                        .as_deref()
                        .is_some_and(|l| super::selection::language_matches(l, language))
            })
    }))
}

pub(super) async fn remember(
    pool: &PgPool,
    language: &str,
    proposal: &Proposal,
    resolution: &Resolution,
    editions: &[RecommendationEdition],
) -> Result<(), sqlx::Error> {
    let (title, author) = keys(proposal);
    let (verified_title, verified_author) = keys(&resolution.proposal);
    sqlx::query(
        "INSERT INTO external_book_knowledge
        (title_key,author_key,verified_title_key,verified_author_key,language,name,editions,identities)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
        ON CONFLICT (title_key,author_key,language) DO UPDATE SET conflicted=true
        WHERE NOT (external_book_knowledge.identities && EXCLUDED.identities)",
    )
    .bind(title)
    .bind(author)
    .bind(verified_title)
    .bind(verified_author)
    .bind(language)
    .bind(Json(resolution.shared_name()))
    .bind(Json(editions))
    .bind(crate::books::verifications::edition_keys(editions))
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::sources::BookCandidate;

    #[sqlx::test]
    async fn knowledge_distinguishes_author_language_and_conflicting_isbns(pool: PgPool) {
        let proposal = Proposal {
            title: "《正義》".into(),
            author: "A B".into(),
        };
        let res = Resolution::original(proposal.clone());
        let edition = |isbn: &str| RecommendationEdition {
            work_id: None,
            book: BookCandidate {
                source: "Google Books".into(),
                source_id: "same-source".into(),
                title: "正义".into(),
                authors: Some("A B".into()),
                isbn: Some(isbn.into()),
                language: Some("zh".into()),
                publication_year: None,
                description: None,
                source_url: None,
            },
        };
        remember(&pool, "zh-TW", &proposal, &res, &[edition("9780306406157")])
            .await
            .unwrap();
        let mut other = Proposal {
            title: "正义".into(),
            author: "a  b".into(),
        };
        assert!(find(&pool, "zh-TW", &other).await.unwrap().is_some());
        assert!(find(&pool, "es", &other).await.unwrap().is_none());
        other.author = "Others".into();
        assert!(find(&pool, "zh-TW", &other).await.unwrap().is_none());
        remember(&pool, "zh-TW", &proposal, &res, &[edition("9780140449334")])
            .await
            .unwrap();
        assert!(find(&pool, "zh-TW", &proposal).await.unwrap().is_none());
    }
}
