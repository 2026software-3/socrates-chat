//! Bibliographic lookup. Credentials stay server-side; provider failures never trigger fallback.
mod cache;
use super::search_keys;
use crate::observability::diagnostics::Failure;
use async_trait::async_trait;
use futures_util::{StreamExt, TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::sync::Mutex;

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
    remaining: Duration,
    ids: Vec<String>,
    isbn: Option<String>,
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
// Share only successful public responses within one generation. Eligibility,
// language and identity are checked separately for each proposal.
type Cell<T> = Arc<tokio::sync::OnceCell<T>>;
type Cells<T> = std::collections::HashMap<String, Cell<T>>;
#[derive(Default)]
struct GoogleCache {
    pool: Option<sqlx::PgPool>,
    volumes: Cells<Value>,
    searches: Cells<Vec<String>>,
}
tokio::task_local! {
    static GOOGLE: std::cell::RefCell<GoogleCache>;
}

pub(super) async fn with_volume_cache<T>(
    pool: Option<&sqlx::PgPool>,
    work: impl Future<Output = T>,
) -> T {
    GOOGLE
        .scope(
            GoogleCache {
                pool: pool.cloned(),
                ..Default::default()
            }
            .into(),
            work,
        )
        .await
}

fn volume_cell(id: &str) -> Cell<Value> {
    GOOGLE
        .try_with(|cache| {
            cache
                .borrow_mut()
                .volumes
                .entry(id.to_owned())
                .or_default()
                .clone()
        })
        .unwrap_or_default()
}

pub(super) fn search_key(query: &str) -> String {
    query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn search_cell(query: &str) -> Cell<Vec<String>> {
    GOOGLE
        .try_with(|cache| {
            cache
                .borrow_mut()
                .searches
                .entry(search_key(query))
                .or_default()
                .clone()
        })
        .unwrap_or_default()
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
        let mut response = request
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
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|err| {
            BookSourceError::new(
                provider,
                if err.is_timeout() {
                    Failure::Timeout
                } else {
                    Failure::ConnectionFailed
                },
            )
        })? {
            if bytes.len() + chunk.len() > 1_000_000 {
                return Err(BookSourceError::new(provider, Failure::InvalidOutput));
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes)
            .map_err(|_| BookSourceError::new(provider, Failure::InvalidOutput))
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
            .filter(|b| matches_query(b, query))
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
        let mut seen = std::collections::HashSet::new();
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
                exact_title = super::recommendations::title_matches(title, &actual);
                if !super::recommendations::possible_search_title(title, &actual) {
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
                    super::recommendations::trace::record(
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

    async fn google_batch(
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
                Some(a) => format!("{}|author:{}", search_key(query), search_key(a)),
                None => search_key(query),
            };
            let cell = search_cell(&key);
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

    async fn google_details(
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
        let cell = volume_cell(&id);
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

    // Resolve an edition's author reference on the fixed provider host, never a URL from data.
    // One author per edition keeps the search, three editions and authors within ten seconds.
    async fn edition_author(&self, edition: &Value) -> Result<Option<String>, BookSourceError> {
        let Some(key) = edition.pointer("/authors/0/key").and_then(Value::as_str) else {
            return Ok(None);
        };
        if !key
            .strip_prefix("/authors/OL")
            .and_then(|s| s.strip_suffix('A'))
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        {
            return Ok(None);
        }
        let mut url = reqwest::Url::parse(&self.openlibrary)
            .map_err(|_| BookSourceError::new(BookProvider::OpenLibrary, Failure::InvalidOutput))?;
        url.set_path(&format!("{key}.json"));
        url.set_query(None);
        let author = self
            .json(self.client.get(url), BookProvider::OpenLibrary)
            .await?;
        Ok(if author.get("key").and_then(Value::as_str) == Some(key) {
            text(&author, "name")
        } else {
            None
        })
    }

    async fn openlibrary_with_budget(
        &self,
        query: &str,
        recommendation: bool,
    ) -> Result<Vec<RecommendationEdition>, BookSourceError> {
        tokio::time::timeout(
            self.provider_timeout,
            self.lookup_openlibrary(query, recommendation),
        )
        .await
        .map_err(|_| {
            crate::books::recommendations::trace::record(
                "source_budget_error",
                serde_json::json!({"provider":"Open Library","class":"timeout"}),
            );
            BookSourceError::new(BookProvider::OpenLibrary, Failure::Timeout)
        })?
    }

    async fn lookup_openlibrary(
        &self,
        query: &str,
        recommendation: bool,
    ) -> Result<Vec<RecommendationEdition>, BookSourceError> {
        // Share the existing one-hour search cache, with a provider-specific
        // key. Only a complete, successful zero-hit response is a miss.
        let miss = recommendation
            .then(|| cache::Lookup::new("search", &format!("ol-empty-v1:{}", search_key(query))))
            .flatten();
        if let Some(cache) = &miss
            && cache.read::<bool>().await == Some(true)
        {
            super::recommendations::trace::record("open_library_empty_hit", serde_json::json!({}));
            return Ok(Vec::new());
        }
        let payload=self.json(self.client.get(&self.openlibrary).query(&[("q",query),("limit","5"),("fields","key,title,author_name,editions,editions.key,editions.title,editions.language")]),BookProvider::OpenLibrary).await?;
        let docs = payload
            .get("docs")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                BookSourceError::new(BookProvider::OpenLibrary, Failure::InvalidOutput)
            })?;
        let mut results = Vec::new();
        if docs.is_empty()
            && payload.get("error").is_none()
            && payload["numFound"].as_u64() == Some(0)
            && let Some(cache) = miss
        {
            cache.save(&true).await;
        }
        // Keep one edition per work in the teacher search. Recommendation search can
        // spend any remaining lookups on editions already returned under the same work.
        let mut edition_keys = Vec::new();
        for index in 0..if recommendation { 3 } else { 1 } {
            for work in docs.iter().take(5) {
                let key = work
                    .pointer("/editions/docs")
                    .and_then(Value::as_array)
                    .and_then(|rows| rows.get(index))
                    .and_then(|row| row.get("key"))
                    .and_then(Value::as_str);
                if let Some(key) = key {
                    edition_keys.push((work, key));
                }
            }
            if edition_keys.len() >= 5 {
                break;
            }
        }
        for (work, edition) in edition_keys
            .into_iter()
            .take(if recommendation { 3 } else { 5 })
        {
            let code = edition.strip_prefix("/books/").unwrap_or(edition);
            if code.len() < 4
                || !code.starts_with("OL")
                || !code.ends_with('M')
                || !code[2..code.len() - 1].chars().all(|c| c.is_ascii_digit())
            {
                continue;
            }
            let mut url = reqwest::Url::parse(&self.openlibrary).map_err(|_| {
                BookSourceError::new(BookProvider::OpenLibrary, Failure::InvalidOutput)
            })?;
            url.set_path(&format!("/books/{code}.json"));
            url.set_query(None);
            let data = self
                .json(self.client.get(url), BookProvider::OpenLibrary)
                .await?;
            // A returned edition must identify the requested edition, not a different record.
            let expected_key = format!("/books/{code}");
            if data.get("key").and_then(Value::as_str) != Some(expected_key.as_str()) {
                continue;
            }
            let Some(title) = text(&data, "title") else {
                continue;
            };
            // Do not assign work-level authors/languages/ISBNs to a specific edition.
            let authors = if recommendation {
                self.edition_author(&data).await?
            } else {
                None
            };
            let candidate = BookCandidate {
                source: "Open Library".into(),
                source_id: format!("/books/{code}"),
                title,
                authors,
                language: data
                    .pointer("/languages/0/key")
                    .and_then(Value::as_str)
                    .and_then(|v| v.strip_prefix("/languages/"))
                    .map(str::to_owned),
                publication_year: text(&data, "publish_date").and_then(|s| year(&s)),
                isbn: data
                    .get("isbn_13")
                    .or_else(|| data.get("isbn_10"))
                    .and_then(Value::as_array)
                    .and_then(|a| a.iter().find_map(|s| s.as_str().and_then(isbn13))),
                source_url: Some(format!("https://openlibrary.org/books/{code}")),
                description: description(&data),
            };
            if recommendation
                || matches_query(&candidate, query)
                || work
                    .get("author_name")
                    .and_then(Value::as_array)
                    .is_some_and(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .any(|name| name.to_lowercase().contains(&query.to_lowercase()))
                    })
            {
                let work_id =
                    work.get("key")
                        .and_then(Value::as_str)
                        .filter(|key| {
                            key.strip_prefix("/works/OL")
                                .and_then(|key| key.strip_suffix('W'))
                                .is_some_and(|id| {
                                    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
                                })
                                && data.get("works").and_then(Value::as_array).is_some_and(
                                    |works| {
                                        works.iter().any(|work| {
                                            work.get("key").and_then(Value::as_str) == Some(*key)
                                        })
                                    },
                                )
                        })
                        .map(str::to_owned);
                results.push(RecommendationEdition {
                    work_id,
                    book: candidate,
                });
            }
        }
        Ok(results)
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
pub(super) fn classify_google_error(status: u16, body: &[u8]) -> Failure {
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
// Search credits only determine detail priority. Drop a result only when
// both sides are unambiguous full names in the same script with no overlap.
// Missing, translated, abbreviated and multi-author credits still get details.
// A volume may repeat its entire subtitle in both fields.
fn append_subtitle(title: &mut String, subtitle: &str) {
    if !title
        .split_once([':', '：'])
        .is_some_and(|(_, s)| search_key(s) == search_key(subtitle))
    {
        title.push_str(": ");
        title.push_str(subtitle);
    }
}

fn search_author(wanted: &str, item: &Value) -> Option<bool> {
    let names = item["volumeInfo"]["authors"].as_array()?;
    let wanted = hanconv::t2s(search_key(wanted));
    if names
        .iter()
        .filter_map(Value::as_str)
        .any(|name| hanconv::t2s(search_key(name)) == wanted)
    {
        return Some(true);
    }
    let [single] = names.as_slice() else {
        return None;
    };
    let actual = hanconv::t2s(search_key(single.as_str()?));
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

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn year(s: &str) -> Option<String> {
    s.split(|c: char| !c.is_ascii_digit())
        .find(|s| s.len() == 4)
        .map(str::to_owned)
}
fn description(v: &Value) -> Option<String> {
    v.get("description")?
        .as_str()
        .or_else(|| v.pointer("/description/value")?.as_str())
        .and_then(super::description::plain)
}
fn google_id(item: &Value) -> Option<String> {
    let id = text(item, "id")?;
    valid_google_id(&id).then_some(id)
}
fn valid_google_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
fn google_isbns(item: &Value) -> impl Iterator<Item = String> + '_ {
    item.pointer("/volumeInfo/industryIdentifiers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("identifier")?.as_str().and_then(isbn13))
}

fn google_candidate(item: &Value) -> Option<BookCandidate> {
    let id = google_id(item)?;
    let v = item.get("volumeInfo")?;
    let title = text(v, "title")?;
    Some(BookCandidate {
        source: "Google Books".into(),
        source_id: id.clone(),
        title,
        authors: v
            .get("authors")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .filter(|s| !s.is_empty()),
        language: text(v, "language"),
        publication_year: text(v, "publishedDate").and_then(|s| year(&s)),
        isbn: google_isbns(item).next(),
        source_url: Some(format!("https://books.google.com/books?id={id}")),
        description: description(v),
    })
}
fn matches_query(book: &BookCandidate, query: &str) -> bool {
    if let Some(isbn) = isbn13(query) {
        return book.isbn.as_deref() == Some(&isbn);
    }
    let haystack =
        format!("{} {}", book.title, book.authors.as_deref().unwrap_or("")).to_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_lowercase()))
}
/// ISBN-10/13 checksum and canonical comparison; no provider guesses.
pub fn isbn13(value: &str) -> Option<String> {
    let s: String = value
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    let s = s.to_uppercase();
    if s.len() == 10 {
        let digits: Option<Vec<u32>> = s
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if i == 9 && c == 'X' {
                    Some(10)
                } else {
                    c.to_digit(10)
                }
            })
            .collect();
        let digits = digits?;
        if digits
            .iter()
            .enumerate()
            .map(|(i, n)| (10 - i as u32) * n)
            .sum::<u32>()
            % 11
            != 0
        {
            return None;
        }
        let prefix = format!("978{}", &s[..9]);
        let sum: u32 = prefix
            .chars()
            .enumerate()
            .map(|(i, c)| {
                c.to_digit(10).expect("ISBN prefix is all digits") * if i % 2 == 0 { 1 } else { 3 }
            })
            .sum();
        return Some(format!("{prefix}{}", (10 - sum % 10) % 10));
    }
    if s.len() != 13
        || !s.bytes().all(|c| c.is_ascii_digit())
        || !(s.starts_with("978") || s.starts_with("979"))
    {
        return None;
    }
    (s.bytes()
        .enumerate()
        .map(|(i, c)| (c - b'0') as u32 * if i % 2 == 0 { 1 } else { 3 })
        .sum::<u32>()
        % 10
        == 0)
        .then_some(s)
}

fn ol_key(value: &str, kind: &str, suffix: char) -> bool {
    value
        .strip_prefix(&format!("/{kind}/OL"))
        .and_then(|v| v.strip_suffix(suffix))
        .is_some_and(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()))
}
impl HttpBookSource {
    fn ol_url(&self, path: &str) -> Result<reqwest::Url, BookSourceError> {
        let mut url = reqwest::Url::parse(&self.openlibrary)
            .map_err(|_| BookSourceError::new(BookProvider::OpenLibrary, Failure::ServiceError))?;
        url.set_path(path);
        url.set_query(None);
        Ok(url)
    }
    async fn lookup_related(
        &self,
        book: &crate::books::store::Book,
    ) -> Result<Vec<RelatedEdition>, BookSourceError> {
        let mut works = Vec::<(String, String)>::new();
        if let Some(reference) = book
            .external_sources
            .iter()
            .find(|r| r.source == "Open Library" && ol_key(&r.source_id, "books", 'M'))
        {
            let data = self
                .json(
                    self.client
                        .get(self.ol_url(&format!("{}.json", reference.source_id))?),
                    BookProvider::OpenLibrary,
                )
                .await?;
            if data.get("key").and_then(Value::as_str) != Some(reference.source_id.as_str()) {
                return Err(BookSourceError::new(
                    BookProvider::OpenLibrary,
                    Failure::InvalidOutput,
                ));
            }
            for w in data
                .get("works")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(key) = w
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|k| ol_key(k, "works", 'W'))
                {
                    works.push((key.to_owned(), book.title.clone()));
                }
            }
        } else {
            let mut request = self
                .client
                .get(&self.openlibrary)
                .query(&[("limit", "3"), ("fields", "key,title")]);
            if let Some(isbn) = &book.isbn {
                request = request.query(&[("isbn", isbn)]);
            } else {
                request = request.query(&[("title", &book.title)]);
                if let Some(author) = &book.authors {
                    request = request.query(&[("author", author)]);
                }
            }
            let data = self.json(request, BookProvider::OpenLibrary).await?;
            for w in data
                .get("docs")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    BookSourceError::new(BookProvider::OpenLibrary, Failure::InvalidOutput)
                })?
                .iter()
                .take(3)
            {
                if let Some(raw) = w.get("key").and_then(Value::as_str) {
                    let key = if raw.starts_with("OL") {
                        format!("/works/{raw}")
                    } else {
                        raw.to_owned()
                    };
                    if ol_key(&key, "works", 'W') {
                        works.push((key, text(w, "title").unwrap_or_else(|| book.title.clone())));
                    }
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut seen_works = std::collections::HashSet::new();
        let mut groups = std::collections::BTreeMap::<String, Vec<RelatedEdition>>::new();
        for (key, title) in works
            .into_iter()
            .filter(|(k, _)| seen_works.insert(k.clone()))
            .take(3)
        {
            let data = self
                .json(
                    self.client
                        .get(self.ol_url(&format!("{key}/editions.json"))?)
                        .query(&[("limit", "100")]),
                    BookProvider::OpenLibrary,
                )
                .await?;
            for entry in data
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    BookSourceError::new(BookProvider::OpenLibrary, Failure::InvalidOutput)
                })?
                .iter()
                .take(100)
            {
                let Some(id) = entry
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|v| ol_key(v, "books", 'M'))
                else {
                    continue;
                };
                if !seen.insert(id.to_owned()) {
                    continue;
                }
                if let Some(relations) = entry.get("works").and_then(Value::as_array)
                    && !relations
                        .iter()
                        .any(|w| w.get("key").and_then(Value::as_str) == Some(key.as_str()))
                {
                    continue;
                }
                let Some(edition_title) = text(entry, "title") else {
                    continue;
                };
                let candidate = BookCandidate {
                    source: "Open Library".into(),
                    source_id: id.to_owned(),
                    title: edition_title,
                    authors: None,
                    language: entry
                        .pointer("/languages/0/key")
                        .and_then(Value::as_str)
                        .and_then(|s| s.strip_prefix("/languages/"))
                        .map(str::to_owned),
                    publication_year: text(entry, "publish_date").and_then(|s| year(&s)),
                    isbn: entry
                        .get("isbn_13")
                        .or_else(|| entry.get("isbn_10"))
                        .and_then(Value::as_array)
                        .and_then(|a| a.iter().find_map(|v| v.as_str().and_then(isbn13))),
                    source_url: Some(format!("https://openlibrary.org{id}")),
                    description: description(entry),
                };
                if book
                    .external_sources
                    .iter()
                    .any(|r| r.source == candidate.source && r.source_id == candidate.source_id)
                    || candidate
                        .isbn
                        .as_ref()
                        .is_some_and(|i| book.isbn.as_ref() == Some(i))
                {
                    continue;
                }
                groups
                    .entry(candidate.language.clone().unwrap_or_default())
                    .or_default()
                    .push(RelatedEdition {
                        work_id: key.clone(),
                        work_title: title.clone(),
                        book: candidate,
                    });
            }
        }
        // Interleave languages so a work's numerous English editions do not hide other translations.
        let mut out = Vec::new();
        let mut groups: Vec<_> = groups.into_values().map(|v| v.into_iter()).collect();
        while out.len() < 20 {
            let previous = out.len();
            for group in &mut groups {
                if let Some(v) = group.next() {
                    out.push(v);
                    if out.len() == 20 {
                        break;
                    }
                }
            }
            if out.len() == previous {
                break;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, http::StatusCode, routing::get};
    use serde_json::json;
    use std::io;
    use tracing_subscriber::fmt::MakeWriter;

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

    #[tokio::test]
    async fn classifies_google_books_and_open_library_failures() {
        let cases = [
            (
                StatusCode::FORBIDDEN,
                json!({"error":{"code":403,"message":"Permission denied on the service.","details":[{"reason":"ACCESS_DENIED"}]}}).to_string(),
                BookSourceError::http(BookProvider::GoogleBooks, 403, Failure::InvalidKey),
            ),
            (
                StatusCode::FORBIDDEN,
                json!({"error":{"code":403,"message":"Daily Limit Exceeded","errors":[{"reason":"dailyLimitExceeded"}]}}).to_string(),
                BookSourceError::http(BookProvider::GoogleBooks, 403, Failure::QuotaExceeded),
            ),
            (
                StatusCode::BAD_REQUEST,
                json!({"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","details":[{"reason":"API_KEY_INVALID"}]}}).to_string(),
                BookSourceError::http(BookProvider::GoogleBooks, 400, Failure::InvalidKey),
            ),
            (
                StatusCode::TOO_MANY_REQUESTS,
                json!({"error":{"code":429,"message":"Too many requests"}}).to_string(),
                BookSourceError::http(BookProvider::GoogleBooks, 429, Failure::RateLimited),
            ),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "upstream error".to_owned(),
                BookSourceError::http(BookProvider::GoogleBooks, 500, Failure::ServiceError),
            ),
            (
                StatusCode::OK,
                "{not-json".to_owned(),
                BookSourceError::new(BookProvider::GoogleBooks, Failure::InvalidOutput),
            ),
        ];

        for (status, body, expected) in cases {
            let (url, server) = mock_server(
                status,
                body,
                StatusCode::OK,
                json!({"docs":[]}).to_string(),
                false,
            )
            .await;
            let src = HttpBookSource::with_urls(
                Some("synthetic-key".into()),
                format!("{url}/volumes"),
                format!("{url}/search.json"),
            );
            let err = src.search("ethics").await.unwrap_err();
            assert_eq!(err, expected);
            server.abort();
        }

        let (url, server) = mock_server(
            StatusCode::OK,
            "{}".to_owned(),
            StatusCode::OK,
            "{}".to_owned(),
            true,
        )
        .await;
        let src = HttpBookSource::with_urls(
            Some("synthetic-key".into()),
            format!("{url}/volumes"),
            format!("{url}/search.json"),
        )
        // flaky-ok: Google 假服務永遠不回應（pending），逾時必定先於回應發生；機器慢也只會更晚失敗，結果不變
        .with_provider_timeout(Duration::from_millis(50));
        let err = src.search("ethics").await.unwrap_err();
        assert_eq!(
            err,
            BookSourceError::new(BookProvider::GoogleBooks, Failure::Timeout)
        );
        server.abort();

        let (url, server) = mock_server(
            StatusCode::OK,
            "{}".to_owned(),
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable".to_owned(),
            false,
        )
        .await;
        let src =
            HttpBookSource::with_urls(None, format!("{url}/volumes"), format!("{url}/search.json"));
        let err = src.search("ethics").await.unwrap_err();
        assert_eq!(
            err,
            BookSourceError::http(BookProvider::OpenLibrary, 503, Failure::ServiceError)
        );
        server.abort();
    }

    #[derive(Clone, Default)]
    struct Captured(Arc<std::sync::Mutex<Vec<u8>>>);
    struct Sink(Arc<std::sync::Mutex<Vec<u8>>>);
    impl io::Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl<'a> MakeWriter<'a> for Captured {
        type Writer = Sink;
        fn make_writer(&'a self) -> Sink {
            Sink(self.0.clone())
        }
    }

    #[tokio::test]
    async fn warn_logs_omit_api_key_query_and_upstream_body() {
        let captured = Captured::default();
        let subscriber = crate::observability::logging::json_subscriber()
            .with_env_filter(crate::observability::logging::env_filter(Some("warn")))
            .with_writer(captured.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let (url, server) = mock_server(
            StatusCode::FORBIDDEN,
            json!({"error":{"code":403,"message":"secret-body-marker"}}).to_string(),
            StatusCode::OK,
            "{}".to_owned(),
            false,
        )
        .await;
        let src = HttpBookSource::with_urls(
            Some("AIza-synthetic-secret-key".into()),
            format!("{url}/volumes"),
            format!("{url}/search.json"),
        );
        let err = src.search("secret-query-text").await.unwrap_err();
        assert_eq!(
            err,
            BookSourceError::http(BookProvider::GoogleBooks, 403, Failure::InvalidKey)
        );
        server.abort();

        let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        assert!(logs.contains("google_books"), "{logs}");
        assert!(logs.contains("invalid_key"), "{logs}");
        assert!(logs.contains("403"), "{logs}");
        assert!(!logs.contains("AIza-synthetic-secret-key"), "{logs}");
        assert!(!logs.contains("secret-query-text"), "{logs}");
        assert!(!logs.contains("secret-body-marker"), "{logs}");
    }
}

#[cfg(test)]
mod volume_tests {
    use super::*;

    #[tokio::test]
    async fn share_equivalent_searches_only_within_a_generation() {
        let first = with_volume_cache(None, async {
            let a = search_cell("Book  Title");
            let b = search_cell("book title");
            assert!(Arc::ptr_eq(&a, &b));
            assert!(!Arc::ptr_eq(&search_cell("正義"), &search_cell("正义")));
            assert!(!Arc::ptr_eq(&search_cell("Book: Guide"), &a));
            assert!(a.get_or_try_init(|| async { Err(()) }).await.is_err());
            assert!(b.get().is_none());
            a
        })
        .await;
        with_volume_cache(None, async {
            assert!(!Arc::ptr_eq(&first, &search_cell("book title")));
        })
        .await;
    }

    #[tokio::test]
    async fn concurrent_queries_share_only_successful_details_within_one_run() {
        let first = with_volume_cache(None, async {
            let a = volume_cell("a");
            let b = volume_cell("a");
            assert!(!Arc::ptr_eq(&a, &volume_cell("b")));
            assert!(a.get_or_try_init(|| async { Err(()) }).await.is_err());
            let (x, y) = tokio::join!(
                a.get_or_init(|| async { Value::from(1) }),
                b.get_or_init(|| async { Value::from(2) })
            );
            assert_eq!(x, y);
            a
        })
        .await;
        with_volume_cache(None, async {
            assert!(!Arc::ptr_eq(&first, &volume_cell("a")));
        })
        .await;
    }
}

#[cfg(test)]
mod description_tests {
    use super::*;
    #[test]
    fn descriptions_are_plain_text_for_search_and_teacher_input() {
        let html = r#"<p class="lead">甲<b>乙</b>&nbsp;&amp; 丙</p><p>2 &lt; 3<br/>下一行</p><script>ignored()</script>"#;
        let expected = Some("甲乙 & 丙\n2 < 3\n下一行");
        assert_eq!(
            description(&serde_json::json!({"description":html})).as_deref(),
            expected
        );
        assert_eq!(
            description(&serde_json::json!({"description":{"value":html}})).as_deref(),
            expected
        );
        let book = crate::books::normalize_book(crate::books::store::BookData {
            title: "甲".into(),
            description: Some(html.into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(book.description.as_deref(), expected);
        assert_eq!(
            description(&serde_json::json!({"description":"<p>  <br></p>"})),
            None
        );
        assert_eq!(
            description(&serde_json::json!({"description":"x < y && y > z"})).as_deref(),
            Some("x < y && y > z")
        );
    }
}
