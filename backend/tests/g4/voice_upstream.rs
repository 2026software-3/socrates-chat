//! 語音供應商與節點的回應：不跟隨重新導向，讀取有大小上限。

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use axum::{
    Router,
    body::{Body, Bytes},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{any, post},
};
use futures_util::stream;
use serde_json::json;
use socrates_chat_backend::voice::{
    OpenAiVoice, VoiceError, VoiceProvider,
    orchestrator::{HttpRealtimeAsr, HttpRealtimeTts, RealtimeAsr, RealtimeTts, VoiceBackendError},
};

use crate::common::test_config;

/// 「hi」的上限：（2 個字元 + 10 秒餘裕）× 每秒位元組數。
const PCM_LIMIT: usize = 12 * 48_000;
const MP3_LIMIT: usize = 12 * 20_000;
const TRANSCRIPT_LIMIT: usize = 1024 * 1024;

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn openai_voice(base: &str) -> OpenAiVoice {
    let mut config = test_config();
    config.openai_base_url = base.to_string();
    config.openai_stt_model = Some("stt-test".into());
    config.openai_tts_model = Some("tts-test".into());
    OpenAiVoice::from_config(&config)
}

/// 每個端點都轉到另一個服務；回傳節點位址與另一個服務收到的請求數。
async fn redirecting_node(status: StatusCode) -> (String, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let other = serve(Router::new().fallback(any(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        async { axum::Json(json!({"text": "other service"})) }
    })))
    .await;
    let node = serve(Router::new().fallback(any(move || {
        let location = format!("{other}/elsewhere");
        async move { (status, [(header::LOCATION, location)]) }
    })))
    .await;
    (node, hits)
}

#[tokio::test]
async fn redirects_are_not_followed() {
    for status in [
        StatusCode::FOUND,
        StatusCode::SEE_OTHER,
        StatusCode::TEMPORARY_REDIRECT,
        StatusCode::PERMANENT_REDIRECT,
    ] {
        let (node, hits) = redirecting_node(status).await;
        assert_eq!(
            HttpRealtimeAsr::new(&node, "m")
                .transcribe(vec![0; 64], "zh")
                .await,
            Err(VoiceBackendError::ServerError)
        );
        assert_eq!(
            HttpRealtimeTts::new(&node, "m", None)
                .synthesize_pcm("hi", "en")
                .await,
            Err(VoiceBackendError::ServerError)
        );
        let voice = openai_voice(&node);
        assert_eq!(
            voice.transcribe(vec![0; 64], "audio/webm", "zh").await,
            Err(VoiceError::Failed)
        );
        assert_eq!(voice.speak("hi", "en").await, Err(VoiceError::Failed));
        assert_eq!(
            voice.speak_openai_fallback("hi", "en", "k", "m").await,
            Err(VoiceError::Failed)
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0, "{status}");
    }
}

/// `chunked` 時不帶 Content-Length，分段送出。
async fn node_returning(body: Vec<u8>, chunked: bool) -> String {
    let body = Bytes::from(body);
    serve(Router::new().fallback(post(move || {
        let body = body.clone();
        async move {
            if !chunked {
                return body.into_response();
            }
            let parts: Vec<Result<Bytes, std::io::Error>> = body
                .chunks(16 * 1024)
                .map(|c| Ok(Bytes::copy_from_slice(c)))
                .collect();
            Body::from_stream(stream::iter(parts)).into_response()
        }
    })))
    .await
}

#[tokio::test]
async fn synthesized_audio_is_limited_by_the_text_length() {
    for chunked in [false, true] {
        let node = node_returning(vec![0; PCM_LIMIT], chunked).await;
        let pcm = HttpRealtimeTts::new(node, "m", None)
            .synthesize_pcm("hi", "en")
            .await;
        assert_eq!(pcm.map(|b| b.len()), Ok(PCM_LIMIT));

        let node = node_returning(vec![0; PCM_LIMIT + 1], chunked).await;
        let pcm = HttpRealtimeTts::new(node, "m", None)
            .synthesize_pcm("hi", "en")
            .await;
        assert_eq!(pcm, Err(VoiceBackendError::ServerError));

        let node = node_returning(vec![0; MP3_LIMIT], chunked).await;
        let mp3 = openai_voice(&node).speak("hi", "en").await;
        assert_eq!(mp3.map(|b| b.len()), Ok(MP3_LIMIT));

        let node = node_returning(vec![0; MP3_LIMIT + 1], chunked).await;
        let voice = openai_voice(&node);
        assert_eq!(voice.speak("hi", "en").await, Err(VoiceError::Failed));
        assert_eq!(
            voice.speak_openai_fallback("hi", "en", "k", "m").await,
            Err(VoiceError::Failed)
        );
    }
}

fn transcript_of_size(bytes: usize) -> Vec<u8> {
    let empty = json!({"text": ""}).to_string().len();
    json!({"text": "a".repeat(bytes - empty)})
        .to_string()
        .into_bytes()
}

#[tokio::test]
async fn transcripts_are_limited() {
    for chunked in [false, true] {
        let node = node_returning(transcript_of_size(TRANSCRIPT_LIMIT), chunked).await;
        assert!(
            HttpRealtimeAsr::new(&node, "m")
                .transcribe(vec![0; 64], "en")
                .await
                .is_ok()
        );
        assert!(
            openai_voice(&node)
                .transcribe(vec![0; 64], "audio/webm", "en")
                .await
                .is_ok()
        );

        let node = node_returning(transcript_of_size(TRANSCRIPT_LIMIT + 1), chunked).await;
        assert_eq!(
            HttpRealtimeAsr::new(&node, "m")
                .transcribe(vec![0; 64], "en")
                .await,
            Err(VoiceBackendError::ServerError)
        );
        assert_eq!(
            openai_voice(&node)
                .transcribe(vec![0; 64], "audio/webm", "en")
                .await,
            Err(VoiceError::Failed)
        );
    }
}
