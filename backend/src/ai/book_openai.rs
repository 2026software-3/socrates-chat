//! Fixed OpenAI endpoints for the shared catalog and transient query vectors.
//! Resolve keys for every request, including each batch of a long-running backfill.
use crate::{
    ai::route::is_eligible,
    system_ai::key_store,
    teacher_keys::{crypto::KeyCipher, store::KeyStatus, usage},
};
use serde_json::Value;
use sqlx::PgPool;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(Clone)]
pub(crate) struct BookOpenAi {
    cipher: Arc<KeyCipher>,
    rotation: Arc<AtomicUsize>,
    client: reqwest::Client,
    url: String,
}

impl BookOpenAi {
    pub(crate) fn new(cipher: Arc<KeyCipher>, path: &str, timeout: Duration) -> Option<Self> {
        Some(Self {
            cipher,
            rotation: Arc::default(),
            client: reqwest::Client::builder()
                .timeout(timeout)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .ok()?,
            url: format!("https://api.openai.com/v1/{path}"),
        })
    }

    pub(crate) async fn post(&self, pool: &PgPool, model: &str, body: Value) -> Result<Value, ()> {
        let mut keys = key_store::keys_for(pool, &self.cipher, "openai")
            .await
            .map_err(|_| ())?;
        keys.retain(is_eligible);
        if keys.is_empty() {
            return Err(());
        }
        let start = self.rotation.fetch_add(1, Ordering::Relaxed) % keys.len();
        keys.rotate_left(start);
        for key in keys {
            let operation = if self.url.ends_with("/embeddings") {
                "embedding"
            } else {
                "catalog_digest"
            };
            let timer = crate::books::recommendations::trace::Timer::request("openai", operation);
            let result = self.send(key.secret(), &body).await;
            timer.finish(matches!(&result, Ok((200..=299, _, _))));
            let tokens = result.as_ref().ok().and_then(|(status, _, value)| {
                if !(200..=299).contains(status) {
                    return None;
                }
                let u = &value["usage"];
                match u["input_tokens"].as_i64() {
                    Some(input) => Some((input, u["output_tokens"].as_i64()?)),
                    None => Some((u["total_tokens"].as_i64()?, 0)),
                }
            });
            if let Err(e) = key_store::record_usage(pool, key.id, "openai", model, tokens).await {
                usage::log_record_failure(&e);
            }
            let (status, retry, value) = result?;
            let state = match status {
                200..=299 => KeyStatus::Ok,
                401 => KeyStatus::Invalid,
                // A restricted key may still work for other system operations.
                403 => continue,
                402 => KeyStatus::QuotaExhausted,
                429 if super::genai_provider::is_quota_value(&value) => KeyStatus::QuotaExhausted,
                429 => KeyStatus::RateLimited,
                _ => return Err(()),
            };
            if (state != KeyStatus::Ok || key.status != KeyStatus::Ok)
                && let Err(e) = key_store::set_status_after(pool, &key, state, retry).await
            {
                tracing::warn!(class=%crate::error::db_error_class(&e), "failed to record system book key status");
            }
            if state == KeyStatus::Ok {
                return Ok(value);
            }
        }
        Err(())
    }

    async fn send(&self, key: &str, body: &Value) -> Result<(u16, Option<Duration>, Value), ()> {
        let mut response = self
            .client
            .post(&self.url)
            .bearer_auth(key)
            .json(body)
            .send()
            .await
            .map_err(|_| ())?;
        let status = response.status().as_u16();
        let retry = response
            .headers()
            .get("retry-after")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.parse().ok())
            .map(Duration::from_secs);
        let mut bytes = Vec::new();
        while let Some(part) = response.chunk().await.map_err(|_| ())? {
            if bytes.len() + part.len() > 2_000_000 {
                return Err(());
            }
            bytes.extend_from_slice(&part);
        }
        Ok((
            status,
            retry,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    #[cfg(test)]
    pub(crate) fn synthetic(url: String) -> Self {
        let mut client = Self::new(
            Arc::new(Self::test_cipher()),
            "unused",
            Duration::from_secs(20),
        )
        .unwrap();
        client.url = url;
        client
    }

    #[cfg(test)]
    pub(crate) fn test_cipher() -> KeyCipher {
        KeyCipher::parse("k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=").unwrap()
    }

    #[cfg(test)]
    pub(crate) async fn seed(pool: &PgPool) -> uuid::Uuid {
        let id = sqlx::query_scalar(
            "INSERT INTO users(email) VALUES ('books@example.org') RETURNING id",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        key_store::add(pool, &Self::test_cipher(), id, "openai", "synthetic")
            .await
            .unwrap();
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        routing::post,
    };
    use serde_json::json;

    #[sqlx::test]
    async fn only_system_openai_keys_rotate_and_fail_over(pool: PgPool) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = BookOpenAi::synthetic(format!("http://{}/", listener.local_addr().unwrap()));
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let observed = calls.clone();
        let app = Router::new().route(
            "/",
            post(move |headers: HeaderMap| {
                let mut events = observed.lock().unwrap();
                let n = match headers["authorization"].to_str().unwrap() {
                    "Bearer first" => 1,
                    "Bearer second" => 2,
                    _ => panic!("unexpected credential"),
                };
                events.push(n);
                let status = if events.len() == 3 {
                    StatusCode::TOO_MANY_REQUESTS
                } else {
                    StatusCode::OK
                };
                async move { (status, Json(json!({"usage":{"total_tokens":8}}))) }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let id = sqlx::query_scalar(
            "INSERT INTO users(email) VALUES ('key-owner@example.org') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        crate::teacher_keys::store::add(&pool, &client.cipher, id, "openai", "teacher-only")
            .await
            .unwrap();
        key_store::add(&pool, &client.cipher, id, "anthropic", "other-provider")
            .await
            .unwrap();
        assert!(client.post(&pool, "model", json!({})).await.is_err());
        assert!(calls.lock().unwrap().is_empty());
        for key in ["first", "second"] {
            key_store::add(&pool, &client.cipher, id, "openai", key)
                .await
                .unwrap();
        }
        for _ in 0..4 {
            client.post(&pool, "model", json!({})).await.unwrap();
        }
        assert_eq!(*calls.lock().unwrap(), vec![1, 2, 1, 2, 2]);
        let usage: (i64, i64, i64) = sqlx::query_as(
            "SELECT sum(requests)::bigint, sum(input_tokens)::bigint, sum(unreported_requests)::bigint
             FROM system_ai_usage WHERE provider='openai'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(usage, (5, 32, 1));
        sqlx::query("DELETE FROM system_api_keys WHERE provider='openai'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(client.post(&pool, "model", json!({})).await.is_err());
        server.abort();
    }
}
