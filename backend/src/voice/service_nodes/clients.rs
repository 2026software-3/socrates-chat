use std::sync::Arc;

use async_trait::async_trait;
use sqlx::PgPool;

use crate::voice::{
    node_health::UrlClientCache,
    orchestrator::{HttpRealtimeAsr, HttpRealtimeTts, RealtimeAsr, RealtimeTts, VoiceBackendError},
};

use super::{Kind, VoiceServiceNodes, pool::with_node};

pub struct PooledAsr {
    nodes: Arc<VoiceServiceNodes>,
    pool: PgPool,
    model: String,
    clients: UrlClientCache<HttpRealtimeAsr>,
}

impl PooledAsr {
    pub fn new(nodes: Arc<VoiceServiceNodes>, pool: PgPool, model: String) -> Self {
        Self {
            nodes,
            pool,
            model,
            clients: UrlClientCache::default(),
        }
    }
}

#[async_trait]
impl RealtimeAsr for PooledAsr {
    async fn transcribe(
        &self,
        wav_16k: Vec<u8>,
        iso_lang: &str,
    ) -> Result<String, VoiceBackendError> {
        with_node(&self.nodes, &self.pool, Kind::Asr, |node| {
            let client = self.clients.get_or_insert(&node.url, || {
                HttpRealtimeAsr::new(&node.url, self.model.clone())
            });
            let wav = wav_16k.clone();
            async move { client.transcribe(wav, iso_lang).await }
        })
        .await
    }
}

pub struct PooledTts {
    nodes: Arc<VoiceServiceNodes>,
    pool: PgPool,
    model: String,
    voice: Option<String>,
    clients: UrlClientCache<HttpRealtimeTts>,
}

impl PooledTts {
    pub fn new(
        nodes: Arc<VoiceServiceNodes>,
        pool: PgPool,
        model: String,
        voice: Option<String>,
    ) -> Self {
        Self {
            nodes,
            pool,
            model,
            voice,
            clients: UrlClientCache::default(),
        }
    }
}

#[async_trait]
impl RealtimeTts for PooledTts {
    async fn synthesize_pcm(
        &self,
        text: &str,
        iso_lang: &str,
    ) -> Result<Vec<u8>, VoiceBackendError> {
        with_node(&self.nodes, &self.pool, Kind::Tts, |node| {
            let client = self.clients.get_or_insert(&node.url, || {
                HttpRealtimeTts::new(&node.url, self.model.clone(), self.voice.clone())
            });
            async move { client.synthesize_pcm(text, iso_lang).await }
        })
        .await
    }
}
