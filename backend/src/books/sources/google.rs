//! Google Books search, volume detail fetching, and error classification.
use std::collections::HashSet;

use futures_util::{StreamExt, TryStreamExt, stream};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    books::{collapse_lower, search_keys},
    observability::diagnostics::Failure,
};

use super::{
    BookProvider, BookSourceError, GoogleBatch, GoogleTail, HttpBookSource, RecommendationEdition,
    cache,
    parse::{google_candidate, google_id, google_isbns, isbn13, text, valid_google_id},
};

#[derive(Deserialize)]
struct GoogleErrorResponse {
    #[serde(default)]
    error: GoogleErrorBody,
}

#[derive(Default, Deserialize)]
struct GoogleErrorBody {
    #[serde(default)]
    message: String,
    #[serde(default)]
    errors: Vec<GoogleErrorReason>,
    #[serde(default)]
    details: Vec<GoogleErrorDetail>,
}

#[derive(Deserialize)]
struct GoogleErrorReason {
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
struct GoogleErrorDetail {
    #[serde(default)]
    reason: String,
}

pub(in crate::books) fn classify_google_error(status: u16, body: &[u8]) -> Failure {
    const QUOTA_REASONS: [&str; 3] = [
        "dailyLimitExceeded",
        "userRateLimitExceeded",
        "RATE_LIMIT_EXCEEDED",
    ];
    const QUOTA_MESSAGES: [&str; 2] = ["Daily Limit Exceeded", "User Rate Limit Exceeded"];
    const KEY_REASONS: [&str; 2] = ["API_KEY_INVALID", "keyInvalid"];

    let parsed = serde_json::from_slice::<GoogleErrorResponse>(body).ok();
    if let Some(parsed) = parsed {
        let reasons = parsed
            .error
            .errors
            .iter()
            .map(|item| item.reason.as_str())
            .chain(parsed.error.details.iter().map(|d| d.reason.as_str()))
            .collect::<Vec<_>>();
        let is_quota = QUOTA_MESSAGES
            .iter()
            .any(|msg| parsed.error.message.eq_ignore_ascii_case(msg))
            || reasons.iter().any(|r| QUOTA_REASONS.contains(r));
        if is_quota {
            return Failure::QuotaExceeded;
        }
        if status == 400
            && (reasons.iter().any(|r| KEY_REASONS.contains(r))
                || parsed.error.message.contains("API key not valid"))
        {
            return Failure::InvalidKey;
        }
    }
    if matches!(status, 401 | 403) {
        Failure::InvalidKey
    } else {
        Failure::ServiceError
    }
}

impl HttpBookSource {
    async fn google_json(
        &self,
        request: reqwest::RequestBuilder,
        operation: &'static str,
    ) -> Result<Value, BookSourceError> {
        search_keys::lookup(
            request.timeout(self.provider_timeout),
            search_keys::GOOGLE,
            operation,
            self.key.as_deref(),
            None,
        )
        .await
        .map_err(|(status, class)| match status {
            Some(code) => BookSourceError::http(BookProvider::GoogleBooks, code, class),
            None => BookSourceError::new(BookProvider::GoogleBooks, class),
        })
    }

    async fn google_search(&self, query: &str) -> Result<Vec<Value>, BookSourceError> {
        let payload = self
            .google_json(
                self.client.get(&self.google).query(&[
                    ("q", query),
                    ("maxResults", "5"),
                    ("printType", "books"),
                ]),
                "search",
            )
            .await?;
        // A malformed response is a failure, not a reason to switch providers.
        if !payload.is_object() || payload.get("error").is_some() {
            return Err(BookSourceError::new(
                BookProvider::GoogleBooks,
                Failure::InvalidOutput,
            ));
        }
        let empty = Vec::new();
        let items = match payload.get("items") {
            Some(v) => v.as_array().ok_or_else(|| {
                BookSourceError::new(BookProvider::GoogleBooks, Failure::InvalidOutput)
            })?,
            None if payload.get("totalItems").and_then(Value::as_u64) == Some(0) => &empty,
            None => {
                return Err(BookSourceError::new(
                    BookProvider::GoogleBooks,
                    Failure::InvalidOutput,
                ));
            }
        };
        Ok(items.clone())
    }

    async fn google_ids(
        &self,
        query: &str,
        isbn: Option<&String>,
        author: Option<&str>,
        key: &str,
    ) -> Result<Vec<String>, BookSourceError> {
        let lookup = cache::Lookup::new("search", &format!("v36:{key}"));
        if let Some(cache) = &lookup
            && let Some(ids) = cache.read::<Vec<String>>().await
            && ids.len() <= 5
            && ids.iter().all(|id| valid_google_id(id))
        {
            return Ok(ids);
        }
        let items = self.google_search(query).await?;
        // Only recommendation queries use the quoted title format. ISBN
        // evidence, missing search titles and teacher lookups always get details.
        let title = if (author.is_some() || lookup.is_some()) && isbn.is_none() {
            query
                .strip_prefix('"')
                .and_then(|q| q.split_once('"'))
                .map(|(title, _)| title)
        } else {
            None
        };
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        let mut exact = Vec::new();
        let mut uncertain = Vec::new();
        let mut valid = true;
        for item in items {
            let Some(id) = google_id(&item) else {
                valid = false;
                continue;
            };
            if isbn.is_some_and(|expected| !google_isbns(&item).any(|n| &n == expected)) {
                continue;
            }
            let mut exact_title = false;
            if let Some(title) = title
                && let Some(info) = item.get("volumeInfo")
                && let Some(mut actual) = text(info, "title")
            {
                if let Some(subtitle) = text(info, "subtitle") {
                    append_subtitle(&mut actual, &subtitle);
                }
                exact_title = crate::books::recommendations::title_matches(title, &actual);
                if !crate::books::recommendations::possible_search_title(title, &actual) {
                    crate::books::recommendations::trace::record(
                        "google_title_skipped",
                        serde_json::json!({}),
                    );
                    continue;
                }
            }
            if !seen.insert(id.clone()) {
                continue;
            }
            match author.and_then(|wanted| search_author(wanted, &item)) {
                Some(false) => {
                    crate::books::recommendations::trace::record(
                        "google_author_skipped",
                        serde_json::json!({}),
                    );
                    continue;
                }
                Some(true) if exact_title => exact.push(id),
                Some(true) => ids.push(id),
                None => uncertain.push(id),
            }
            if author.is_none() && ids.len() + uncertain.len() == 5 {
                break;
            }
        }
        exact.extend(ids);
        exact.extend(uncertain);
        exact.truncate(5);
        let ids = exact;
        // An empty list is a normal short-lived miss. Do not remember errors.
        if valid && let Some(cache) = lookup {
            cache.save(&ids).await;
        }
        Ok(ids)
    }

    pub(super) async fn google_batch(
        &self,
        query: &str,
        limit: usize,
        concurrency: usize,
        expected_author: Option<&str>,
    ) -> Result<GoogleBatch, BookSourceError> {
        let isbn = isbn13(query);
        let isbn_query = isbn.as_ref().map(|s| format!("isbn:{s}"));
        let started = tokio::time::Instant::now();
        tokio::time::timeout(self.provider_timeout, async {
            let query = isbn_query.as_deref().unwrap_or(query);
            // A bare title can serve several proposals. Isolate filtered ID lists
            // by author, but keep volume responses shared across all variants.
            let author = expected_author.filter(|_| isbn.is_none()).map(|fallback| {
                query
                    .split('"')
                    .nth(3)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(fallback)
            });
            let key = match author {
                Some(a) => format!("{}|author:{}", collapse_lower(query), collapse_lower(a)),
                None => collapse_lower(query),
            };
            let cell = cache::search_cell(&key);
            let mut ids = cell
                .get_or_try_init(|| self.google_ids(query, isbn.as_ref(), author, &key))
                .await?
                .clone();
            let rest = (ids.len() > limit).then(|| ids.split_off(limit));
            let books = self.google_details(ids, isbn.as_ref(), concurrency).await?;
            // Model selection between batches does not consume upstream I/O time.
            let tail = rest.map(|ids| GoogleTail {
                ids,
                isbn,
                remaining: self.provider_timeout.saturating_sub(started.elapsed()),
            });
            Ok(GoogleBatch { books, tail })
        })
        .await
        .map_err(|_| {
            crate::books::recommendations::trace::record(
                "source_budget_error",
                serde_json::json!({"provider":"Google Books","class":"timeout"}),
            );
            BookSourceError::new(BookProvider::GoogleBooks, Failure::Timeout)
        })?
    }

    pub(super) async fn google_details(
        &self,
        ids: Vec<String>,
        isbn: Option<&String>,
        concurrency: usize,
    ) -> Result<Vec<RecommendationEdition>, BookSourceError> {
        let mut details = stream::iter(ids.into_iter().enumerate())
            .map(|(index, id)| async move {
                self.google_detail(id, isbn).await.map(|item| (index, item))
            })
            .buffer_unordered(concurrency)
            .try_collect::<Vec<_>>()
            .await?;
        details.sort_by_key(|(index, _)| *index);
        Ok(details.into_iter().filter_map(|(_, item)| item).collect())
    }

    async fn google_detail(
        &self,
        id: String,
        isbn: Option<&String>,
    ) -> Result<Option<RecommendationEdition>, BookSourceError> {
        let cell = cache::volume_cell(&id);
        let detail = cell
            .get_or_try_init(|| async {
                let lookup = cache::Lookup::new("detail", &id);
                if let Some(cache) = &lookup
                    && let Some(saved) = cache.read::<Value>().await
                    && saved["id"].as_str() == Some(id.as_str())
                    && google_candidate(&saved).is_some()
                {
                    return Ok(saved);
                }
                // Acquire inside the cell so followers never hold a slot.
                let slot = self
                    .detail_slots
                    .acquire()
                    .await
                    .expect("detail semaphore stays open");
                let mut url = reqwest::Url::parse(&self.google).map_err(|_| {
                    BookSourceError::new(BookProvider::GoogleBooks, Failure::InvalidOutput)
                })?;
                url.path_segments_mut()
                    .map_err(|_| {
                        BookSourceError::new(BookProvider::GoogleBooks, Failure::InvalidOutput)
                    })?
                    .pop_if_empty()
                    .push(&id);
                url.set_query(None);
                url.set_fragment(None);
                let detail = self.google_json(self.client.get(url), "detail").await?;
                if !detail.is_object() || detail.get("error").is_some() {
                    return Err(BookSourceError::new(
                        BookProvider::GoogleBooks,
                        Failure::InvalidOutput,
                    ));
                }
                drop(slot);
                if let Some(cache) = lookup
                    && detail["id"].as_str() == Some(id.as_str())
                    && google_candidate(&detail).is_some()
                {
                    // Keep only public fields used by the parser, including all
                    // ISBNs for independent checks on later queries.
                    let mut fields = serde_json::Map::new();
                    for key in [
                        "title",
                        "subtitle",
                        "authors",
                        "language",
                        "publishedDate",
                        "description",
                        "industryIdentifiers",
                    ] {
                        if let Some(value) = detail["volumeInfo"].get(key) {
                            fields.insert(key.to_owned(), value.clone());
                        }
                    }
                    cache
                        .save(&serde_json::json!({"id":id,"volumeInfo":fields}))
                        .await;
                }
                Ok::<_, BookSourceError>(detail)
            })
            .await?;
        if detail.get("id").and_then(Value::as_str) != Some(id.as_str()) {
            return Ok(None);
        }
        let Some(mut book) = google_candidate(detail) else {
            return Ok(None);
        };
        if let Some(expected) = isbn {
            if !google_isbns(detail).any(|i| &i == expected) {
                return Ok(None);
            }
            book.isbn = Some(expected.clone());
        }
        if let Some(subtitle) = detail
            .get("volumeInfo")
            .and_then(|info| text(info, "subtitle"))
        {
            append_subtitle(&mut book.title, &subtitle);
        }
        Ok(Some(RecommendationEdition {
            work_id: None,
            book,
        }))
    }
}

// Search credits only determine detail priority. Drop a result only when
// both sides are unambiguous full names in the same script with no overlap.
// Missing, translated, abbreviated and multi-author credits still get details.
fn append_subtitle(title: &mut String, subtitle: &str) {
    if !title
        .split_once([':', '：'])
        .is_some_and(|(_, s)| collapse_lower(s) == collapse_lower(subtitle))
    {
        title.push_str(": ");
        title.push_str(subtitle);
    }
}

fn search_author(wanted: &str, item: &Value) -> Option<bool> {
    let names = item["volumeInfo"]["authors"].as_array()?;
    let wanted = hanconv::t2s(collapse_lower(wanted));
    if names
        .iter()
        .filter_map(Value::as_str)
        .any(|name| hanconv::t2s(collapse_lower(name)) == wanted)
    {
        return Some(true);
    }
    let [single] = names.as_slice() else {
        return None;
    };
    let actual = hanconv::t2s(collapse_lower(single.as_str()?));
    let latin = |s: &str| {
        s.split_whitespace().count() >= 2
            && s.split_whitespace()
                .all(|w| w.len() >= 2 && w.chars().all(|c| c.is_ascii_alphabetic()))
    };
    let han = |s: &str| {
        (3..=4).contains(&s.chars().count())
            && s.chars().all(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
    };
    if (latin(&wanted)
        && latin(&actual)
        && !wanted
            .split_whitespace()
            .any(|w| actual.split_whitespace().any(|a| a == w)))
        || (han(&wanted) && han(&actual) && !wanted.chars().any(|c| actual.contains(c)))
    {
        return Some(false);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::sources::{BookSource, RecommendationSource, with_volume_cache};
    use axum::{Router, http::StatusCode, routing::get};
    use serde_json::json;

    async fn mock_server(
        google_status: StatusCode,
        google_body: String,
        ol_status: StatusCode,
        ol_body: String,
        hang_google: bool,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let app = Router::new()
            .route(
                "/volumes",
                get(move || {
                    let body = google_body.clone();
                    async move {
                        if hang_google {
                            std::future::pending::<()>().await;
                        }
                        (google_status, body)
                    }
                }),
            )
            .route(
                "/search.json",
                get(move || {
                    let body = ol_body.clone();
                    async move { (ol_status, body) }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, handle)
    }

    #[sqlx::test]
    async fn ol_only_caches_complete_empty_recommendation_searches(pool: sqlx::PgPool) {
        let (url, server) = mock_server(
            StatusCode::OK,
            "{}".into(),
            StatusCode::OK,
            json!({"numFound":0,"docs":[]}).to_string(),
            false,
        )
        .await;
        let source =
            HttpBookSource::with_urls(None, format!("{url}/volumes"), format!("{url}/search.json"));
        let query = r#""Test Book" "Test Author""#;
        let search = || source.search_recommendations(RecommendationSource::OpenLibrary, query);
        assert!(
            with_volume_cache(Some(&pool), search())
                .await
                .unwrap()
                .is_empty()
        );
        server.abort();
        let _ = server.await;
        assert!(
            with_volume_cache(Some(&pool), search())
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            with_volume_cache(Some(&pool), source.search(query))
                .await
                .is_err()
        );
        sqlx::query("UPDATE google_book_cache SET expires_at=now()-interval '1 hour'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(with_volume_cache(Some(&pool), search()).await.is_err());
        assert!(with_volume_cache(Some(&pool), search()).await.is_err());
    }

    #[tokio::test]
    async fn google_prioritizes_exact_title_and_author_without_dropping_uncertain_authors() {
        let body = json!({"items":[
            {"id":"partial","volumeInfo":{"title":"Justice and Society","authors":["Test Author"]}},
            {"id":"duplicate","volumeInfo":{"title":"Justice : The Choice","subtitle":"The Choice","authors":["Test Author"]}},
            {"id":"uncredited","volumeInfo":{"title":"Justice"}},
            {"id":"other","volumeInfo":{"title":"Justice","authors":["Different Writer"]}},
            {"id":"exact","volumeInfo":{"title":"Justice","authors":["Test Author"],"language":"fr"}}
        ]});
        let (url, server) = mock_server(
            StatusCode::OK,
            body.to_string(),
            StatusCode::OK,
            String::new(),
            false,
        )
        .await;
        let source = HttpBookSource::with_urls(
            Some("synthetic".into()),
            format!("{url}/volumes"),
            format!("{url}/search.json"),
        );
        let ids = source
            .google_ids(
                r#""Justice" "Test Author""#,
                None,
                Some("Test Author"),
                "test",
            )
            .await
            .unwrap();
        assert_eq!(ids, ["duplicate", "exact", "partial", "uncredited"]);
        let ids = source
            .google_ids(
                r#""Justice: The Choice" "Test Author""#,
                None,
                Some("Test Author"),
                "subtitle",
            )
            .await
            .unwrap();
        server.abort();
        assert_eq!(ids.first().unwrap(), "duplicate");
    }
}
