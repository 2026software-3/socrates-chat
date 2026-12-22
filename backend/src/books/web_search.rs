//! Optional public-book name lookup. Only title/author queries leave the backend.
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Serialize, Deserialize)]
pub struct WebBookPage {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug)]
pub struct BookSearchError;

#[async_trait]
pub trait BookWebSearch: Send + Sync {
    async fn search(
        &self,
        query: &str,
        language: &str,
    ) -> Result<Vec<WebBookPage>, BookSearchError>;
}

pub struct BraveBookSearch {
    client: reqwest::Client,
    key: String,
    url: String,
}
impl BraveBookSearch {
    pub fn new(key: String) -> Self {
        Self::with_url(key, "https://api.search.brave.com/res/v1/web/search".into())
    }
    /// Fixed test endpoint injection, never accepted from application requests.
    pub fn with_url(key: String, url: String) -> Self {
        Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .build()
                .expect("static HTTP configuration"),
            key,
            url,
        }
    }
}
#[async_trait]
impl BookWebSearch for BraveBookSearch {
    async fn search(
        &self,
        query: &str,
        language: &str,
    ) -> Result<Vec<WebBookPage>, BookSearchError> {
        let mut response = self
            .client
            .get(&self.url)
            .header("X-Subscription-Token", &self.key)
            .query(&[
                ("q", query),
                ("count", "5"),
                ("country", "ALL"),
                (
                    "search_lang",
                    match language {
                        "en" => "en",
                        "es" => "es",
                        _ => "zh-hant",
                    },
                ),
            ])
            .send()
            .await
            .map_err(|_| BookSearchError)?;
        if !response.status().is_success() {
            return Err(BookSearchError);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| BookSearchError)? {
            if bytes.len() + chunk.len() > 1_000_000 {
                return Err(BookSearchError);
            }
            bytes.extend_from_slice(&chunk);
        }
        let body: Value = serde_json::from_slice(&bytes).map_err(|_| BookSearchError)?;
        let results = match body.pointer("/web/results") {
            Some(value) => value.as_array().ok_or(BookSearchError)?.as_slice(),
            None if body.get("query").is_some() && body.get("error").is_none() => &[],
            None => return Err(BookSearchError),
        };
        Ok(results
            .iter()
            .take(5)
            .filter_map(|row| {
                let title = row["title"].as_str()?;
                let url = row["url"].as_str()?;
                let parsed = reqwest::Url::parse(url).ok()?;
                if !matches!(parsed.scheme(), "https" | "http")
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                {
                    return None;
                }
                Some(WebBookPage {
                    title: title.chars().take(300).collect(),
                    url: url.chars().take(2000).collect(),
                    snippet: row["description"]
                        .as_str()
                        .unwrap_or("")
                        .chars()
                        .take(1200)
                        .collect(),
                })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::Query, http::HeaderMap, routing::get};
    use serde_json::json;
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    #[tokio::test]
    async fn search_uses_language_and_bounds_results_without_fetching_page_urls() {
        let queries = Arc::new(Mutex::new(Vec::new()));
        let recorded = queries.clone();
        let app=Router::new().route("/",get(move |Query(params):Query<HashMap<String,String>>,headers:HeaderMap| {
            assert_eq!(headers["x-subscription-token"],"synthetic-key");
            assert_eq!(params["count"],"5");
            recorded.lock().unwrap().push(params["search_lang"].clone());
            async {Json(json!({"web":{"results":[
                {"title":"Synthetic","url":"https://example.test/book","description":"X".repeat(1300)},
                {"title":"Invalid","url":"file:///etc/passwd"},
                {"title":"Invalid","url":"https://user:secret@example.test/"}
            ]}}))}
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = BraveBookSearch::with_url("synthetic-key".into(), url);
        for language in ["zh-TW", "en", "es"] {
            let books = client.search("Synthetic Author", language).await.unwrap();
            assert_eq!(books.len(), 1);
            assert_eq!(books[0].snippet.chars().count(), 1200);
        }
        assert_eq!(*queries.lock().unwrap(), ["zh-hant", "en", "es"]);
        server.abort();
    }

    #[tokio::test]
    async fn provider_error_is_distinct_from_normal_zero_results() {
        for (payload, empty) in [
            (json!({"query":{"original":"Synthetic"}}), true),
            (json!({"error":"PRIVATE_PROVIDER_BODY"}), false),
            (json!({"web":{"results":null}}), false),
        ] {
            let app = Router::new().route(
                "/",
                get(move || {
                    let payload = payload.clone();
                    async { Json(payload) }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                axum::serve(listener, app).await.unwrap();
            });
            let result = BraveBookSearch::with_url("synthetic-key".into(), url)
                .search("Synthetic", "en")
                .await;
            if empty {
                assert!(result.unwrap().is_empty());
            } else {
                assert!(result.is_err());
            }
            server.abort();
        }
    }
}
