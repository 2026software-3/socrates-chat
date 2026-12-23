//! OpenAI embedding transport, separate from chat generation and its message history.
use serde::Deserialize;
use std::time::Duration;

pub(crate) const DIMENSIONS: usize = 512;
#[derive(Clone)]
pub struct Embeddings {
    client: reqwest::Client,
    key: String,
    pub(crate) model: String,
    url: String,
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
    pub fn from_env() -> Option<Self> {
        let read = |name| {
            std::env::var(name)
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        Some(Self {
            key: read("BOOK_EMBEDDING_API_KEY")?,
            model: read("BOOK_EMBEDDING_MODEL")?,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .ok()?,
            url: "https://api.openai.com/v1/embeddings".into(),
        })
    }
    pub(crate) async fn embed(&self, input: &[String]) -> Result<(Vec<Vec<f32>>, u64), ()> {
        let mut response=self.client.post(&self.url).bearer_auth(&self.key)
      .json(&serde_json::json!({"model":self.model,"dimensions":DIMENSIONS,"input":input,"encoding_format":"float"}))
      .send().await.map_err(|_|())?.error_for_status().map_err(|_|())?;
        let mut body = Vec::new();
        while let Some(part) = response.chunk().await.map_err(|_| ())? {
            if body.len() + part.len() > 2_000_000 {
                return Err(());
            }
            body.extend_from_slice(&part);
        }
        let mut data: Response = serde_json::from_slice(&body).map_err(|_| ())?;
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

#[cfg(test)]
impl Embeddings {
    pub(crate) fn synthetic(url: String) -> Self {
        Self {
            client: reqwest::Client::new(),
            key: "synthetic".into(),
            model: "synthetic-model".into(),
            url,
        }
    }
}
