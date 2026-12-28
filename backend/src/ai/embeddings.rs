//! OpenAI embedding transport, separate from chat generation and its message history.
use super::book_openai::BookOpenAi;
use crate::teacher_keys::crypto::KeyCipher;
use serde::Deserialize;
use std::{sync::Arc, time::Duration};

#[doc(hidden)]
pub const DIMENSIONS: usize = 512;
#[derive(Clone)]
pub struct Embeddings {
    client: BookOpenAi,
    pub(crate) model: String,
}
impl std::fmt::Debug for Embeddings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Embeddings(redacted)")
    }
}
#[derive(Deserialize)]
struct Row {
    index: usize,
    embedding: Vec<f32>,
}
#[derive(Deserialize)]
struct Response {
    data: Vec<Row>,
    usage: Usage,
    model: String,
}
#[derive(Deserialize)]
struct Usage {
    total_tokens: u64,
}

impl Embeddings {
    pub fn from_env(cipher: Option<Arc<KeyCipher>>) -> Option<Self> {
        let model = std::env::var("BOOK_EMBEDDING_MODEL")
            .ok()?
            .trim()
            .to_owned();
        if model.is_empty() {
            return None;
        }
        Some(Self {
            model,
            client: BookOpenAi::new(cipher?, "embeddings", Duration::from_secs(20))?,
        })
    }
    pub(crate) async fn embed(
        &self,
        pool: &sqlx::PgPool,
        input: &[String],
    ) -> Result<(Vec<Vec<f32>>, u64), ()> {
        let body = serde_json::json!({
            "model": self.model,
            "dimensions": DIMENSIONS,
            "input": input,
            "encoding_format": "float"
        });
        let answer = self.client.post(pool, &self.model, body).await?;
        let mut data: Response = serde_json::from_value(answer).map_err(|_| ())?;
        if data.model != self.model || data.data.len() != input.len() {
            return Err(());
        }
        data.data.sort_by_key(|r| r.index);
        let mut result = Vec::with_capacity(input.len());
        for (index, row) in data.data.into_iter().enumerate() {
            if index != row.index || row.embedding.len() != DIMENSIONS {
                return Err(());
            }
            let norm = row.embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
            if !norm.is_finite() || norm == 0.0 {
                return Err(());
            }
            result.push(row.embedding.into_iter().map(|x| x / norm).collect());
        }
        Ok((result, data.usage.total_tokens))
    }
}

impl Embeddings {
    #[doc(hidden)]
    pub fn synthetic(url: String) -> Self {
        Self {
            client: BookOpenAi::synthetic(url),
            model: "synthetic-model".into(),
        }
    }
}
