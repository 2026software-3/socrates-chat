//! Durable public-book excerpts. Never store discussion or personalized recommendations here.
use std::{collections::HashMap, time::Duration};

use futures_util::{StreamExt, stream};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, types::Json};

use crate::{AppState, books::sources::isbn13, books::web_search::WebBookPage};

use super::selection::{Candidate, Proposal, normalized};

fn key(candidate: &Candidate) -> Option<String> {
    let edition = candidate.editions.first()?;
    let identity = if let Some(isbn) = edition.isbn.as_deref().and_then(isbn13) {
        format!("isbn:{isbn}")
    } else if let Some(source) = edition.external_sources.first() {
        format!("source:{}:{}", source.source, source.source_id)
    } else {
        format!("catalog:{}", edition.book_id?)
    };
    // Metadata edits cannot silently attach another book's content to an existing ID.
    let value = serde_json::json!([
        "book-content-v1",
        identity,
        normalized(&edition.title),
        normalized(edition.authors.as_deref().unwrap_or(""))
    ]);
    Some(
        Sha256::digest(value.to_string().as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

fn valid_pages(candidate: &Candidate, pages: Vec<WebBookPage>) -> Vec<WebBookPage> {
    let Some(edition) = candidate.editions.first() else {
        return Vec::new();
    };
    let title = normalized(&edition.title);
    if title.is_empty() {
        return Vec::new();
    }
    pages
        .into_iter()
        .take(5)
        .filter_map(|page| {
            let url = reqwest::Url::parse(&page.url).ok()?;
            if !matches!(url.scheme(), "http" | "https")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || page.url.chars().count() > 2000
                || page.snippet.trim().is_empty()
            {
                return None;
            }
            let page = WebBookPage {
                title: page.title.chars().take(300).collect(),
                url: page.url,
                snippet: page.snippet.chars().take(1200).collect(),
            };
            let text = normalized(&format!("{} {}", page.title, page.snippet));
            let author_matches = edition.authors.as_deref().is_none_or(|authors| {
                authors.trim().is_empty()
                    || authors.split([',', ';', '、']).any(|author| {
                        let author = normalized(author);
                        !author.is_empty() && text.contains(&author)
                    })
            });
            (text.contains(&title) && author_matches).then_some(page)
        })
        .collect()
}

pub(super) async fn load(pool: &sqlx::PgPool, language: &str, candidates: &mut [Candidate]) {
    let keys: Vec<_> = candidates.iter().filter_map(key).collect();
    if keys.is_empty() {
        return;
    }
    let found = sqlx::query_as::<_, (String, Json<Vec<WebBookPage>>)>(
        "SELECT content_key, pages FROM book_content_sources
         WHERE content_key = ANY($1) AND language = $2",
    )
    .bind(&keys)
    .bind(language)
    .fetch_all(pool)
    .await;
    match found {
        Ok(rows) => {
            let pages: HashMap<_, _> = rows
                .into_iter()
                .map(|(key, pages)| (key, pages.0))
                .collect();
            for candidate in candidates {
                if let Some(pages) = key(candidate).and_then(|key| pages.get(&key).cloned()) {
                    candidate.web_content = valid_pages(candidate, pages);
                }
            }
        }
        Err(error) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "book content read failed")
        }
    }
}

async fn read(
    conn: &mut PgConnection,
    key: &str,
    language: &str,
) -> Result<Option<Vec<WebBookPage>>, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, Json<Vec<WebBookPage>>>(
        "SELECT pages FROM book_content_sources WHERE content_key=$1 AND language=$2",
    )
    .bind(key)
    .bind(language)
    .fetch_optional(conn)
    .await?
    .map(|pages| pages.0))
}

async fn search(state: &AppState, language: &str, candidate: &Candidate) -> Vec<WebBookPage> {
    let (Some(search), Some(edition)) = (&state.book_web_search, candidate.editions.first()) else {
        return Vec::new();
    };
    // Reuse the outbound bibliographic field checks; no model-generated search query is accepted.
    let proposal = Proposal {
        title: edition.title.clone(),
        author: edition
            .authors
            .clone()
            .filter(|a| !a.trim().is_empty())
            .unwrap_or_else(|| "book".into()),
        ..Default::default()
    };
    if proposal.query().is_err() {
        return Vec::new();
    }
    let suffix = match language {
        "en" => "book description",
        "es" => "libro descripción",
        _ => "書籍內容 簡介",
    };
    let query = format!(
        "{} {} {suffix}",
        edition.title,
        edition.authors.as_deref().unwrap_or("")
    )
    .trim()
    .to_owned();
    let pages = match tokio::time::timeout(Duration::from_secs(10), search.search(&query, language))
        .await
    {
        Ok(Ok(pages)) => valid_pages(candidate, pages),
        _ => Vec::new(),
    };
    if !pages.is_empty() {
        return pages;
    }
    let Some(fallback) = &state.book_web_fallback else {
        return pages;
    };
    match tokio::time::timeout(Duration::from_secs(26), fallback.search(&query, language)).await {
        Ok(Ok(pages)) => valid_pages(candidate, pages),
        _ => Vec::new(),
    }
}

async fn supplement_one(
    state: &AppState,
    language: &str,
    candidate: &Candidate,
) -> Vec<WebBookPage> {
    let Some(key) = key(candidate) else {
        return search(state, language, candidate).await;
    };
    let Ok(mut tx) = state.pool.begin().await else {
        return search(state, language, candidate).await;
    };
    // Concurrent conversations requesting the same book share one successful lookup.
    let lock = sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 907))")
        .bind(format!("{key}:{language}"))
        .execute(&mut *tx)
        .await;
    if lock.is_err() {
        drop(tx);
        return search(state, language, candidate).await;
    }
    if let Ok(Some(pages)) = read(&mut tx, &key, language).await {
        let pages = valid_pages(candidate, pages);
        if !pages.is_empty() {
            return pages;
        }
    }
    let pages = search(state, language, candidate).await;
    if let Some(edition) = candidate.editions.first().filter(|_| !pages.is_empty()) {
        let saved = sqlx::query(
            "INSERT INTO book_content_sources (content_key,language,book_title,book_authors,pages)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (content_key,language) DO UPDATE
             SET pages=EXCLUDED.pages, retrieved_at=clock_timestamp()",
        )
        .bind(&key)
        .bind(language)
        .bind(&edition.title)
        .bind(&edition.authors)
        .bind(Json(&pages))
        .execute(&mut *tx)
        .await;
        if let Err(error) = saved {
            tracing::warn!(class = %crate::error::db_error_class(&error), "book content write failed");
        }
    }
    if let Err(error) = tx.commit().await {
        tracing::warn!(class = %crate::error::db_error_class(&error), "book content commit failed");
    }
    pages
}

pub(super) async fn supplement(
    state: &AppState,
    language: &str,
    candidates: &mut [Candidate],
    indices: &[usize],
) -> bool {
    let mut jobs = Vec::new();
    for (index, candidate) in candidates.iter_mut().enumerate() {
        if indices.contains(&index) && candidate.web_content.is_empty() {
            jobs.push(async move {
                candidate.web_content = supplement_one(state, language, candidate).await;
                !candidate.web_content.is_empty()
            });
        }
    }
    stream::iter(jobs)
        .buffer_unordered(super::selection::SEARCH_CONCURRENCY)
        // Drain every lookup even when the first book already has new evidence.
        .fold(false, |any, added| async move { any || added })
        .await
}
