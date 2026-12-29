//! Bibliographic lookup. Credentials stay server-side; provider failures never trigger fallback.
mod cache;
mod google;
mod openlibrary;
mod parse;

pub(in crate::books) use crate::books::collapse_lower as search_key;
#[doc(hidden)]
pub use cache::{search_cell, volume_cell, with_volume_cache};
pub(super) use google::classify_google_error;
pub use parse::isbn13;
pub(super) use parse::{ol_key, valid_google_id};

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::observability::diagnostics::Failure;

use super::{http, search_keys};

#[derive(Clone, Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BookCandidate {
    pub source: String,
    pub source_id: String,
    pub title: String,
    pub authors: Option<String>,
    pub language: Option<String>,
    pub publication_year: Option<String>,
    pub isbn: Option<String>,
    pub source_url: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookProvider {
    GoogleBooks,
    OpenLibrary,
}
impl BookProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GoogleBooks => "google_books",
            Self::OpenLibrary => "open_library",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BookSourceError {
    pub provider: BookProvider,
    pub class: Failure,
    pub http_status: Option<u16>,
}
impl BookSourceError {
    pub fn new(provider: BookProvider, class: Failure) -> Self {
        crate::books::recommendations::trace::record(
            "source_http_error",
            serde_json::json!({"provider":provider.as_str(),"class":class.code(),"http_status":null}),
        );
        Self {
            provider,
            class,
            http_status: None,
        }
    }
    pub fn http(provider: BookProvider, http_status: u16, class: Failure) -> Self {
        crate::books::recommendations::trace::record(
            "source_http_error",
            serde_json::json!({"provider":provider.as_str(),"class":class.code(),"http_status":http_status}),
        );
        Self {
            provider,
            class,
            http_status: Some(http_status),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RelatedEdition {
    pub work_id: String,
    pub work_title: String,
    pub book: BookCandidate,
}

/// A recommendation search may have an independently verified provider work identifier.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecommendationEdition {
    pub work_id: Option<String>,
    pub book: BookCandidate,
}

pub type RecommendationSource = BookProvider;

/// Opaque continuation from the same search, never based on a model-supplied URL.
#[derive(Clone)]
pub struct GoogleTail {
    pub(super) remaining: Duration,
    pub(super) ids: Vec<String>,
    pub(super) isbn: Option<String>,
}

#[derive(Clone)]
pub struct GoogleBatch {
    pub(crate) books: Vec<RecommendationEdition>,
    pub(crate) tail: Option<GoogleTail>,
}

impl GoogleBatch {
    pub(crate) fn complete(books: Vec<RecommendationEdition>) -> Self {
        Self { books, tail: None }
    }
}

#[async_trait]
pub trait BookSource: Send + Sync {
    fn google_available(&self) -> bool {
        true
    }
    async fn search(&self, query: &str) -> Result<Vec<BookCandidate>, BookSourceError>;
    /// A bare ISBN must already be tied to the intended edition by source evidence.
    async fn search_recommendations(
        &self,
        source: RecommendationSource,
        _query: &str,
    ) -> Result<Vec<RecommendationEdition>, BookSourceError> {
        Err(BookSourceError::new(source, Failure::ServiceError))
    }
    async fn first_google_batch(&self, query: &str) -> Result<GoogleBatch, BookSourceError> {
        self.search_recommendations(BookProvider::GoogleBooks, query)
            .await
            .map(GoogleBatch::complete)
    }
    async fn first_google_for_author(
        &self,
        query: &str,
        _author: &str,
    ) -> Result<GoogleBatch, BookSourceError> {
        self.first_google_batch(query).await
    }
    async fn remaining_google_details(
        &self,
        _tail: GoogleTail,
    ) -> Result<Vec<RecommendationEdition>, BookSourceError> {
        Err(BookSourceError::new(
            BookProvider::GoogleBooks,
            Failure::ServiceError,
        ))
    }
    async fn related(
        &self,
        _book: &crate::books::store::Book,
    ) -> Result<Vec<RelatedEdition>, BookSourceError> {
        Err(BookSourceError::new(
            BookProvider::OpenLibrary,
            Failure::ServiceError,
        ))
    }
}

const DETAIL_CONCURRENCY: usize = 2;

pub struct HttpBookSource {
    client: reqwest::Client,
    key: Option<String>,
    provider_timeout: Duration,
    detail_slots: tokio::sync::Semaphore,
    google: String,
    openlibrary: String,
    ol_last_request: Arc<Mutex<Option<tokio::time::Instant>>>,
}

impl HttpBookSource {
    pub fn new(key: Option<String>) -> Self {
        Self::with_urls(
            key,
            "https://www.googleapis.com/books/v1/volumes".into(),
            "https://openlibrary.org/search.json".into(),
        )
    }

    /// Endpoint injection for local fake-server tests; never accepted from API requests.
    pub fn with_urls(key: Option<String>, google: String, openlibrary: String) -> Self {
        Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .user_agent(
                    "socrates-chat-book-lookup (https://github.com/2026software-3/socrates-chat)",
                )
                .build()
                .expect("static HTTP client configuration"),
            key,
            provider_timeout: Duration::from_secs(10),
            detail_slots: tokio::sync::Semaphore::new(3),
            google,
            openlibrary,
            ol_last_request: Arc::default(),
        }
    }

    /// Shorter budgets for deterministic fake-server tests; production defaults to ten seconds.
    pub fn with_provider_timeout(mut self, timeout: Duration) -> Self {
        self.provider_timeout = timeout;
        self
    }

    async fn json(
        &self,
        request: reqwest::RequestBuilder,
        provider: BookProvider,
    ) -> Result<Value, BookSourceError> {
        if provider == BookProvider::OpenLibrary {
            let mut last = self.ol_last_request.lock().await;
            if let Some(at) = *last {
                tokio::time::sleep_until(at + Duration::from_millis(1100)).await;
            }
            *last = Some(tokio::time::Instant::now());
        }
        let timer = super::recommendations::trace::Timer::request("open_library", "lookup");
        let result = self.read_json(request, provider).await;
        timer.finish(result.is_ok());
        result
    }

    async fn read_json(
        &self,
        request: reqwest::RequestBuilder,
        provider: BookProvider,
    ) -> Result<Value, BookSourceError> {
        let response = request
            .timeout(self.provider_timeout)
            .send()
            .await
            .map_err(|err| {
                BookSourceError::new(
                    provider,
                    if err.is_timeout() {
                        Failure::Timeout
                    } else {
                        Failure::ConnectionFailed
                    },
                )
            })?;
        let status = response.status();
        if !status.is_success() {
            let code = status.as_u16();
            let class = if code == 429 {
                Failure::RateLimited
            } else {
                Failure::ServiceError
            };
            return Err(BookSourceError::http(provider, code, class));
        }
        http::read_json(response)
            .await
            .map_err(|err| BookSourceError::new(provider, err.into_failure()))
    }

    async fn lookup(&self, query: &str) -> Result<Vec<BookCandidate>, BookSourceError> {
        if !self.google_available() {
            return Ok(self
                .openlibrary_with_budget(query, false)
                .await?
                .into_iter()
                .map(|edition| edition.book)
                .collect());
        }

        let found: Vec<_> = self
            .google_batch(query, 5, 1, None)
            .await?
            .books
            .into_iter()
            .map(|edition| edition.book)
            .filter(|b| parse::matches_query(b, query))
            .collect();
        if !found.is_empty() {
            return Ok(found);
        }
        // The courtesy queue, search and edition verification share one provider budget.
        Ok(self
            .openlibrary_with_budget(query, false)
            .await?
            .into_iter()
            .map(|e| e.book)
            .collect())
    }
}

fn log_lookup_failure(err: BookSourceError) {
    tracing::warn!(
        provider = err.provider.as_str(),
        class = err.class.code(),
        http_status = err.http_status,
        "external book source lookup failed"
    );
}

#[async_trait]
impl BookSource for HttpBookSource {
    fn google_available(&self) -> bool {
        search_keys::available(search_keys::GOOGLE)
            || self
                .key
                .as_deref()
                .is_some_and(|key| !key.trim().is_empty())
    }

    async fn related(
        &self,
        book: &crate::books::store::Book,
    ) -> Result<Vec<RelatedEdition>, BookSourceError> {
        let result = tokio::time::timeout(self.provider_timeout, self.lookup_related(book))
            .await
            .map_err(|_| BookSourceError::new(BookProvider::OpenLibrary, Failure::Timeout))
            .and_then(|res| res);
        if let Err(err) = &result {
            log_lookup_failure(*err);
        }
        result
    }

    async fn search(&self, query: &str) -> Result<Vec<BookCandidate>, BookSourceError> {
        let result = self.lookup(query.trim()).await;
        if let Err(err) = &result {
            log_lookup_failure(*err);
        }
        result
    }

    async fn first_google_batch(&self, query: &str) -> Result<GoogleBatch, BookSourceError> {
        self.google_batch(query, 2, DETAIL_CONCURRENCY, None).await
    }

    async fn first_google_for_author(
        &self,
        query: &str,
        author: &str,
    ) -> Result<GoogleBatch, BookSourceError> {
        self.google_batch(query, 2, DETAIL_CONCURRENCY, Some(author))
            .await
    }

    async fn remaining_google_details(
        &self,
        tail: GoogleTail,
    ) -> Result<Vec<RecommendationEdition>, BookSourceError> {
        tokio::time::timeout(
            tail.remaining,
            self.google_details(tail.ids, tail.isbn.as_ref(), DETAIL_CONCURRENCY),
        )
        .await
        .map_err(|_| BookSourceError::new(BookProvider::GoogleBooks, Failure::Timeout))?
    }

    async fn search_recommendations(
        &self,
        source: RecommendationSource,
        query: &str,
    ) -> Result<Vec<RecommendationEdition>, BookSourceError> {
        match source {
            RecommendationSource::GoogleBooks => self
                .google_batch(query, 5, DETAIL_CONCURRENCY, None)
                .await
                .map(|batch| batch.books),
            RecommendationSource::OpenLibrary => self.openlibrary_with_budget(query, true).await,
        }
    }
}
