//! Open Library search, edition lookup, and related-edition discovery.
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
};

use serde_json::Value;

use crate::{books::store::Book, observability::diagnostics::Failure};

use super::{
    BookProvider, BookSourceError, HttpBookSource, RecommendationEdition, RelatedEdition,
    parse::{matches_query, ol_key, parse_ol_edition, text},
};

fn interleave_by_language(
    groups: BTreeMap<String, Vec<RelatedEdition>>,
    limit: usize,
) -> Vec<RelatedEdition> {
    // Interleave languages so a work's numerous English editions do not hide other translations.
    let mut out = Vec::new();
    let mut groups: Vec<_> = groups.into_values().map(Vec::into_iter).collect();
    while out.len() < limit {
        let previous = out.len();
        for group in &mut groups {
            if let Some(v) = group.next() {
                out.push(v);
                if out.len() == limit {
                    break;
                }
            }
        }
        if out.len() == previous {
            break;
        }
    }
    out
}

impl HttpBookSource {
    fn ol_url(&self, path: &str, on_err: Failure) -> Result<reqwest::Url, BookSourceError> {
        let mut url = reqwest::Url::parse(&self.openlibrary)
            .map_err(|_| BookSourceError::new(BookProvider::OpenLibrary, on_err))?;
        url.set_path(path);
        url.set_query(None);
        Ok(url)
    }

    // Resolve an edition's author reference on the fixed provider host, never a URL from data.
    // One author per edition keeps the search, three editions and authors within ten seconds.
    async fn edition_author(&self, edition: &Value) -> Result<Option<String>, BookSourceError> {
        let Some(key) = edition.pointer("/authors/0/key").and_then(Value::as_str) else {
            return Ok(None);
        };
        if !ol_key(key, "authors", 'A') {
            return Ok(None);
        }
        let url = self.ol_url(&format!("{key}.json"), Failure::InvalidOutput)?;
        let author = self
            .json(self.client.get(url), BookProvider::OpenLibrary)
            .await?;
        Ok(if author.get("key").and_then(Value::as_str) == Some(key) {
            text(&author, "name")
        } else {
            None
        })
    }

    pub(super) async fn openlibrary_with_budget(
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
            .then(|| {
                super::cache::Lookup::new(
                    "search",
                    &format!("ol-empty-v1:{}", super::search_key(query)),
                )
            })
            .flatten();
        if let Some(cache) = &miss
            && cache.read::<bool>().await == Some(true)
        {
            crate::books::recommendations::trace::record(
                "open_library_empty_hit",
                serde_json::json!({}),
            );
            return Ok(Vec::new());
        }
        let payload = self
            .json(
                self.client.get(&self.openlibrary).query(&[
                    ("q", query),
                    ("limit", "5"),
                    (
                        "fields",
                        "key,title,author_name,editions,editions.key,editions.title,editions.language",
                    ),
                ]),
                BookProvider::OpenLibrary,
            )
            .await?;
        let docs = payload
            .get("docs")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                BookSourceError::new(BookProvider::OpenLibrary, Failure::InvalidOutput)
            })?;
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
        let mut results = Vec::new();
        for (work, edition) in edition_keys
            .into_iter()
            .take(if recommendation { 3 } else { 5 })
        {
            let expected_key = if edition.starts_with("/books/") {
                Cow::Borrowed(edition)
            } else {
                Cow::Owned(format!("/books/{edition}"))
            };
            if !ol_key(&expected_key, "books", 'M') {
                continue;
            }
            let url = self.ol_url(&format!("{expected_key}.json"), Failure::InvalidOutput)?;
            let data = self
                .json(self.client.get(url), BookProvider::OpenLibrary)
                .await?;
            // A returned edition must identify the requested edition, not a different record.
            if data.get("key").and_then(Value::as_str) != Some(expected_key.as_ref()) {
                continue;
            }
            // Do not assign work-level authors/languages/ISBNs to a specific edition.
            let authors = if recommendation {
                self.edition_author(&data).await?
            } else {
                None
            };
            let Some(candidate) = parse_ol_edition(&data, &expected_key, authors) else {
                continue;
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
                            ol_key(key, "works", 'W')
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

    async fn resolve_ol_works(
        &self,
        book: &Book,
    ) -> Result<Vec<(String, String)>, BookSourceError> {
        let mut works = Vec::new();
        if let Some(reference) = book
            .external_sources
            .iter()
            .find(|r| r.source == "Open Library" && ol_key(&r.source_id, "books", 'M'))
        {
            let url = self.ol_url(
                &format!("{}.json", reference.source_id),
                Failure::ServiceError,
            )?;
            let data = self
                .json(self.client.get(url), BookProvider::OpenLibrary)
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
            return Ok(works);
        }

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
            .ok_or_else(|| BookSourceError::new(BookProvider::OpenLibrary, Failure::InvalidOutput))?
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
        Ok(works)
    }

    pub(super) async fn lookup_related(
        &self,
        book: &Book,
    ) -> Result<Vec<RelatedEdition>, BookSourceError> {
        let works = self.resolve_ol_works(book).await?;
        let mut seen = HashSet::new();
        let mut seen_works = HashSet::new();
        let mut groups = BTreeMap::<String, Vec<RelatedEdition>>::new();
        for (key, title) in works
            .into_iter()
            .filter(|(k, _)| seen_works.insert(k.clone()))
            .take(3)
        {
            let url = self.ol_url(&format!("{key}/editions.json"), Failure::ServiceError)?;
            let data = self
                .json(
                    self.client.get(url).query(&[("limit", "100")]),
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
                let Some(candidate) = parse_ol_edition(entry, id, None) else {
                    continue;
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
        Ok(interleave_by_language(groups, 20))
    }
}
