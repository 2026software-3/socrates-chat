//! Fixed OpenAI endpoints for the shared catalog and transient query vectors.
//! Resolve keys for every request, including each batch of a long-running backfill.
use crate::{
    ai::{is_quota_error, key_pool::parse_retry_after, read_bounded_body, route::is_eligible},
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

#[doc(hidden)]
#[derive(Clone)]
pub struct BookOpenAi {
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

    #[doc(hidden)]
    #[expect(
        clippy::result_unit_err,
        reason = "existing internal caller signature preserved for integration test access"
    )]
    pub async fn post(&self, pool: &PgPool, model: &str, body: Value) -> Result<Value, ()> {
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
                429 if is_quota_error(&value) => KeyStatus::QuotaExhausted,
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
        let response = self
            .client
            .post(&self.url)
            .bearer_auth(key)
            .json(body)
            .send()
            .await
            .map_err(|_| ())?;
        let status = response.status().as_u16();
        let retry = parse_retry_after(response.headers());
        let bytes = read_bounded_body(response, 2_000_000).await.ok_or(())?;
        Ok((
            status,
            retry,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    #[doc(hidden)]
    pub fn synthetic(url: String) -> Self {
        Self {
            cipher: Arc::new(Self::test_cipher()),
            rotation: Arc::default(),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()
                .expect("static HTTP configuration"),
            url,
        }
    }

    #[doc(hidden)]
    pub fn test_cipher() -> KeyCipher {
        KeyCipher::parse("k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=")
            .expect("valid synthetic key cipher")
    }

    #[doc(hidden)]
    pub async fn seed(pool: &PgPool) -> uuid::Uuid {
        let id = sqlx::query_scalar(
            "INSERT INTO users(email) VALUES ('books@example.org') RETURNING id",
        )
        .fetch_one(pool)
        .await
        .expect("seed synthetic book user");
        key_store::add(pool, &Self::test_cipher(), id, "openai", "synthetic")
            .await
            .expect("seed synthetic openai key");
        id
    }
}
