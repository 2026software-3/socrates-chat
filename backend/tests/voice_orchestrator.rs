//! Rust 直接語音協調器（`voice_orchestrator` + `voice_vad` + `voice_sentence`）整合測試：
//! 驗證三語 WebSocket 全流程、打斷 `heard_chars`、未出字即放棄（`Abandoned` + `rejoin_message`）、
//! `patch_dialog` 重疊保護、S-15.2 維護模式、權限／CSRF／上限、以及 S-05.4 不保存音訊。
//! 全部使用合成資料與假 ASR／TTS／AI。

mod common;

use std::{
    collections::VecDeque,
    io,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use axum::{
    Router,
    http::{StatusCode, header as http_header},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use common::Script::*;
use common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState, app,
    voice_orchestrator::{RealtimeAsr, RealtimeTts, VoiceBackendError, VoiceEngine, ended_reply},
    voice_vad::{VAD_CHUNK, VadModel},
};
use sqlx::PgPool;
use tokio::{sync::Notify, time::timeout};
use tokio_tungstenite::tungstenite::{Message as WsMsg, client::IntoClientRequest, http::header};
use tracing_subscriber::fmt::MakeWriter;
use uuid::Uuid;

struct QueueVad {
    probs: Arc<Mutex<VecDeque<f32>>>,
    fail: Arc<AtomicBool>,
}

impl VadModel for QueueVad {
    fn speech_prob(&mut self, _chunk_512: &[f32]) -> Result<f32, String> {
        if self.fail.load(Ordering::SeqCst) {
            return Err("vad model failed".into());
        }
        Ok(self.probs.lock().unwrap().pop_front().unwrap_or(0.0))
    }

    fn reset(&mut self) {}
}

struct FakeAsr {
    transcripts: Mutex<VecDeque<String>>,
    calls: Mutex<Vec<(Vec<u8>, String)>>,
    gate: Mutex<Option<Arc<Notify>>>,
}

impl FakeAsr {
    fn new(transcripts: impl IntoIterator<Item = &'static str>) -> Arc<Self> {
        Arc::new(Self {
            transcripts: Mutex::new(transcripts.into_iter().map(String::from).collect()),
            calls: Mutex::new(Vec::new()),
            gate: Mutex::new(None),
        })
    }

    fn gated(
        first_gate: Arc<Notify>,
        transcripts: impl IntoIterator<Item = &'static str>,
    ) -> Arc<Self> {
        Arc::new(Self {
            transcripts: Mutex::new(transcripts.into_iter().map(String::from).collect()),
            calls: Mutex::new(Vec::new()),
            gate: Mutex::new(Some(first_gate)),
        })
    }
}

#[async_trait]
impl RealtimeAsr for FakeAsr {
    async fn transcribe(
        &self,
        wav_16k: Vec<u8>,
        iso_lang: &str,
    ) -> Result<String, VoiceBackendError> {
        self.calls.lock().unwrap().push((wav_16k, iso_lang.into()));
        let maybe_gate = self.gate.lock().unwrap().take();
        if let Some(gate) = maybe_gate {
            gate.notified().await;
        }
        Ok(self
            .transcripts
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_default())
    }
}

struct FakeTts {
    calls: Mutex<Vec<(String, String)>>,
    pcm_per_sentence: Vec<u8>,
    second_gate: Mutex<Option<Arc<Notify>>>,
}

impl FakeTts {
    fn new(pcm_per_sentence: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            pcm_per_sentence,
            second_gate: Mutex::new(None),
        })
    }

    fn with_second_gate(pcm_per_sentence: Vec<u8>, gate: Arc<Notify>) -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            pcm_per_sentence,
            second_gate: Mutex::new(Some(gate)),
        })
    }
}

#[async_trait]
impl RealtimeTts for FakeTts {
    async fn synthesize_pcm(
        &self,
        text: &str,
        iso_lang: &str,
    ) -> Result<Vec<u8>, VoiceBackendError> {
        let maybe_gate = {
            let mut calls = self.calls.lock().unwrap();
            calls.push((text.to_string(), iso_lang.to_string()));
            if calls.len() == 2 {
                self.second_gate.lock().unwrap().take()
            } else {
                None
            }
        };
        if let Some(gate) = maybe_gate {
            gate.notified().await;
        }
        Ok(self.pcm_per_sentence.clone())
    }
}

/// 辨識節點整個壞掉：每次都失敗。
struct ErrAsr;

#[async_trait]
impl RealtimeAsr for ErrAsr {
    async fn transcribe(&self, _wav: Vec<u8>, _lang: &str) -> Result<String, VoiceBackendError> {
        Err(VoiceBackendError::Failed)
    }
}

/// 合成節點整個壞掉：每次都失敗。
struct ErrTts;

#[async_trait]
impl RealtimeTts for ErrTts {
    async fn synthesize_pcm(&self, _text: &str, _lang: &str) -> Result<Vec<u8>, VoiceBackendError> {
        Err(VoiceBackendError::Failed)
    }
}

fn push_speech_and_silence(probs: &Arc<Mutex<VecDeque<f32>>>) {
    let mut q = probs.lock().unwrap();
    for _ in 0..8 {
        q.push_back(0.9);
    }
    for _ in 0..31 {
        q.push_back(0.0);
    }
}

fn push_speech_only(probs: &Arc<Mutex<VecDeque<f32>>>) {
    let mut q = probs.lock().unwrap();
    for _ in 0..8 {
        q.push_back(0.9);
    }
}

fn push_silence_only(probs: &Arc<Mutex<VecDeque<f32>>>) {
    let mut q = probs.lock().unwrap();
    for _ in 0..31 {
        q.push_back(0.0);
    }
}

fn encode_chunks_b64(n_chunks: usize) -> String {
    let pcm = vec![0u8; n_chunks * VAD_CHUNK * 2];
    STANDARD.encode(pcm)
}

async fn send_append(
    tx: &mut futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        WsMsg,
    >,
    n_chunks: usize,
) {
    tx.send(WsMsg::Text(
        json!({
            "type": "input_audio_buffer.append",
            "event_id": "ev",
            "audio": encode_chunks_b64(n_chunks),
        })
        .to_string()
        .into(),
    ))
    .await
    .unwrap();
}

async fn next_event(
    rx: &mut futures_util::stream::SplitStream<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    >,
) -> Value {
    loop {
        let frame = timeout(Duration::from_secs(5), rx.next())
            .await
            .expect("timed out waiting for WS event")
            .expect("WS stream ended")
            .expect("WS error");
        if let WsMsg::Text(raw) = frame {
            return serde_json::from_str(&raw).unwrap();
        }
    }
}

async fn spawn_server(router: Router) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    port
}

async fn connect_voice(
    port: u16,
    conv: &str,
    cookie: &str,
) -> (
    futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        WsMsg,
    >,
    futures_util::stream::SplitStream<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    >,
) {
    connect_voice_in(port, conv, cookie, None).await
}

async fn connect_voice_in(
    port: u16,
    conv: &str,
    cookie: &str,
    language: Option<&str>,
) -> (
    futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        WsMsg,
    >,
    futures_util::stream::SplitStream<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    >,
) {
    let mut url = format!("ws://127.0.0.1:{port}/api/conversations/{conv}/voice");
    if let Some(language) = language {
        url.push_str(&format!("?language={language}"));
    }
    let mut req = url.into_client_request().unwrap();
    req.headers_mut()
        .insert(header::COOKIE, cookie.parse().unwrap());
    req.headers_mut()
        .insert(header::ORIGIN, APP_URL.parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    ws.split()
}

struct Rig {
    app: Router,
    state: AppState,
    ai: Arc<FakeAi>,
    probs: Arc<Mutex<VecDeque<f32>>>,
    vad_fail: Arc<AtomicBool>,
}

fn direct_rig(
    pool: PgPool,
    scripts: Vec<Script>,
    asr: Arc<dyn RealtimeAsr>,
    tts: Arc<dyn RealtimeTts>,
    max_sessions: Option<usize>,
    classroom_ai_routing: bool,
) -> Rig {
    rig_with_idle_timeout(
        pool,
        scripts,
        asr,
        tts,
        max_sessions,
        classroom_ai_routing,
        None,
    )
}

fn rig_with_idle_timeout(
    pool: PgPool,
    scripts: Vec<Script>,
    asr: Arc<dyn RealtimeAsr>,
    tts: Arc<dyn RealtimeTts>,
    max_sessions: Option<usize>,
    classroom_ai_routing: bool,
    idle_timeout: Option<Duration>,
) -> Rig {
    register_fixture_pool(&pool);
    let probs = Arc::new(Mutex::new(VecDeque::new()));
    let probs_clone = probs.clone();
    let vad_fail = Arc::new(AtomicBool::new(false));
    let vad_fail_clone = vad_fail.clone();
    let engine = VoiceEngine::with_parts(
        asr,
        tts,
        Arc::new(move || {
            Box::new(QueueVad {
                probs: probs_clone.clone(),
                fail: vad_fail_clone.clone(),
            })
        }),
        None,
        max_sessions,
    );
    let engine = Arc::new(match idle_timeout {
        Some(idle) => engine.with_idle_timeout(idle),
        None => engine,
    });
    let mut cfg = test_config();
    cfg.classroom_ai_routing = classroom_ai_routing;
    let ai = FakeAi::with(scripts);
    let state =
        AppState::new(pool, cfg, Arc::new(FakeIdentity), ai.clone()).with_voice_engine(engine);
    let router = app(state.clone());
    Rig {
        app: router,
        state,
        ai,
        probs,
        vad_fail,
    }
}

#[sqlx::test]
async fn trilingual_realtime_voice_runs_full_turn_and_routes_languages(pool: PgPool) {
    let cases: [(&str, &str, &str, Vec<&'static str>); 3] = [
        (
            "zh-TW",
            "zh",
            "我的信箱是 student@example.test 我應該拉桿。",
            vec![
                "你為什麼",
                "這樣認為？",
                "請舉一個例子。<<<META>>>{\"question_type\":\"clarify\"}",
            ],
        ),
        (
            "en",
            "en",
            "I think saving five lives justifies pulling the lever.",
            vec![
                "Why do numbers decide moral value? ",
                "What if one were family?<<<META>>>{\"question_type\":\"counter\"}",
            ],
        ),
        (
            "es",
            "es",
            "Creo que salvar a cinco personas es justo.",
            vec![
                "¿Por qué pesa más la mayoría? ",
                "Piénsalo bien.<<<META>>>{\"question_type\":\"clarify\"}",
            ],
        ),
    ];

    for (conv_lang, expected_iso, spoken, reply_chunks) in cases {
        let asr = FakeAsr::new(["unused"]);
        *asr.transcripts.lock().unwrap() = VecDeque::from([spoken.to_string()]);
        let tts = FakeTts::new(vec![1u8; 4800]);
        let r = direct_rig(
            pool.clone(),
            vec![Reply(reply_chunks)],
            asr.clone(),
            tts.clone(),
            None,
            false,
        );
        let a = seed_actors(&r.app).await;
        let conv = start_conversation(&r.app, &a).await;
        let conv_id: Uuid = conv.parse().unwrap();
        sqlx::query("UPDATE conversations SET language = $2 WHERE id = $1")
            .bind(conv_id)
            .bind(conv_lang)
            .execute(&pool)
            .await
            .unwrap();

        let detail = json_body(
            send(
                &r.app,
                get(&format!("/api/conversations/{conv}"), Some(&a.student)),
            )
            .await,
        )
        .await;
        assert_eq!(detail["voice_realtime"], true);

        let port = spawn_server(r.app.clone()).await;
        let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
        assert_eq!(
            next_event(&mut rx).await["type"],
            "sglang.input_audio.accepted"
        );

        push_speech_and_silence(&r.probs);
        send_append(&mut tx, 39).await;

        let mut got_started = false;
        let mut got_stopped = false;
        let mut got_transcript = None;
        let mut got_text = String::new();
        let mut audio_events = 0usize;
        let mut response_id = None;

        loop {
            let ev = next_event(&mut rx).await;
            match ev["type"].as_str().unwrap() {
                "input_audio_buffer.speech_started" => got_started = true,
                "input_audio_buffer.speech_stopped" => got_stopped = true,
                "conversation.item.input_audio_transcription.completed" => {
                    got_transcript = ev["transcript"].as_str().map(String::from);
                }
                "response.created" => {
                    response_id = ev["response"]["id"].as_str().map(String::from);
                }
                "response.output_text.delta" => {
                    got_text.push_str(ev["delta"].as_str().unwrap());
                }
                "response.output_audio.delta" => {
                    assert!(
                        ev["item_id"].as_str().is_some_and(|s| !s.is_empty()),
                        "audio delta must carry non-empty item_id"
                    );
                    assert_eq!(
                        ev["response_id"].as_str(),
                        response_id.as_deref(),
                        "audio delta must match response_id"
                    );
                    audio_events += 1;
                }
                "response.done" => {
                    assert_eq!(ev["response"]["status"], "completed");
                    break;
                }
                other => panic!("unexpected event {other}: {ev}"),
            }
        }

        assert!(got_started && got_stopped, "{conv_lang}");
        assert_eq!(got_transcript.as_deref(), Some(spoken));
        assert!(!got_text.is_empty());
        assert!(audio_events >= 1);

        {
            let asr_calls = asr.calls.lock().unwrap();
            assert_eq!(asr_calls.len(), 1);
            assert_eq!(asr_calls[0].1, expected_iso);
            assert_eq!(&asr_calls[0].0[0..4], b"RIFF");
        }

        {
            let tts_calls = tts.calls.lock().unwrap();
            assert_eq!(
                tts_calls.len(),
                2,
                "expected 2 split sentences for {conv_lang}: {tts_calls:?}"
            );
            assert!(tts_calls.iter().all(|(_, lang)| lang == expected_iso));
        }

        if conv_lang == "zh-TW" {
            let ai_req = r.ai.requests.lock().unwrap().last().cloned().unwrap();
            assert!(
                !ai_req
                    .messages
                    .iter()
                    .any(|m| m.content.contains("student@example.test")),
                "PII email must be masked before reaching AI"
            );
        }

        let after = json_body(
            send(
                &r.app,
                get(&format!("/api/conversations/{conv}"), Some(&a.student)),
            )
            .await,
        )
        .await;
        let msgs = after["messages"].as_array().unwrap();
        assert_eq!(msgs[msgs.len() - 2]["source"], "speech-cascade");
        assert_eq!(msgs[msgs.len() - 1]["role"], "ai");

        let usage = json_body(send(&r.app, get("/api/me/usage", Some(&a.student))).await).await;
        assert_eq!(usage["used"], 1);
        sqlx::query("TRUNCATE classrooms, activities, users RESTART IDENTITY CASCADE")
            .execute(&pool)
            .await
            .unwrap();
    }
}

#[sqlx::test]
async fn barge_in_truncate_saves_heard_chars_for_zh_and_en(pool: PgPool) {
    for (lang, spoken, reply) in [
        (
            "zh-TW",
            "第一句話",
            vec![
                "你為什麼這樣覺得呢？可以再多說明一點嗎？<<<META>>>{\"question_type\":\"clarify\"}",
            ],
        ),
        (
            "en",
            "First statement.",
            vec![
                "Why do you believe that is true right now? Could you give an example?<<<META>>>{\"question_type\":\"clarify\"}",
            ],
        ),
    ] {
        // 48,000 bytes @ 24 kHz 16-bit mono = 1000 ms per sentence；第二句暫停以確保能穩定命中 barge-in
        let asr = FakeAsr::new([spoken]);
        let tts_gate = Arc::new(Notify::new());
        let tts = FakeTts::with_second_gate(vec![0u8; 48_000], tts_gate.clone());
        let r = direct_rig(pool.clone(), vec![Reply(reply)], asr, tts, None, false);
        let a = seed_actors(&r.app).await;
        let conv = start_conversation(&r.app, &a).await;
        let conv_id: Uuid = conv.parse().unwrap();
        sqlx::query("UPDATE conversations SET language = $2 WHERE id = $1")
            .bind(conv_id)
            .bind(lang)
            .execute(&pool)
            .await
            .unwrap();

        let port = spawn_server(r.app.clone()).await;
        let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
        assert_eq!(
            next_event(&mut rx).await["type"],
            "sglang.input_audio.accepted"
        );

        push_speech_and_silence(&r.probs);
        send_append(&mut tx, 39).await;

        let item_id = loop {
            let ev = next_event(&mut rx).await;
            if ev["type"] == "response.output_audio.delta" {
                break ev["item_id"].as_str().unwrap().to_string();
            }
        };

        tx.send(WsMsg::Text(
            json!({
                "type": "conversation.item.truncate",
                "item_id": item_id,
                "content_index": 0,
                "audio_end_ms": 600.0,
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
        tx.send(WsMsg::Text(
            json!({"type": "response.cancel"}).to_string().into(),
        ))
        .await
        .unwrap();

        loop {
            let ev = next_event(&mut rx).await;
            if ev["type"] == "response.done" {
                assert_eq!(ev["response"]["status"], "cancelled");
                break;
            }
        }
        tts_gate.notify_waiters();
        tx.close().await.unwrap();

        // 等背景 save_reply 釋放 generating_since 並寫入 heard_chars
        let heard: Option<i32> = loop {
            let row: (Option<i32>, bool) = sqlx::query_as(
                "SELECT (SELECT heard_chars FROM messages WHERE conversation_id = $1 AND role = 'ai' ORDER BY seq DESC LIMIT 1),
                        (SELECT generating_since IS NULL FROM conversations WHERE id = $1)",
            )
            .bind(conv_id)
            .fetch_one(&pool)
            .await
            .unwrap();
            if row.0.is_some() && row.1 {
                break row.0;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let heard = heard.unwrap();
        assert!(
            heard > 0,
            "expected partial heard_chars > 0 for {lang}, got {heard}"
        );

        sqlx::query("TRUNCATE classrooms, activities, users RESTART IDENTITY CASCADE")
            .execute(&pool)
            .await
            .unwrap();
    }
}

/// 回音漏進麥克風的短聲音：3 塊（約 96 ms）有聲，之後靜音到足以收尾。
fn push_blip(probs: &Arc<Mutex<VecDeque<f32>>>) {
    let mut q = probs.lock().unwrap();
    q.extend([0.9; 3]);
    q.extend([0.0; 31]);
}

/// 讀事件直到某一句的辨識結果，回傳途中的使用者語音事件（含辨識結果）。
async fn speech_events_until_transcript(rx: &mut VoiceRx) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        let ev = next_event(rx).await;
        let kind = ev["type"].as_str().unwrap().to_string();
        if kind.starts_with("input_audio_buffer.") || kind.contains("transcription") {
            let done = kind.contains("transcription");
            seen.push(kind);
            if done {
                return seen;
            }
        }
    }
}

const ONE_REAL_UTTERANCE: [&str; 3] = [
    "input_audio_buffer.speech_started",
    "input_audio_buffer.speech_stopped",
    "conversation.item.input_audio_transcription.completed",
];

/// 30 秒的合成音訊（24 kHz 16-bit mono）：回覆產生完之後，瀏覽器一定還在播。
const LONG_REPLY_PCM_BYTES: usize = 48_000 * 30;

#[sqlx::test]
async fn a_short_echo_does_not_interrupt_a_reply_the_browser_is_still_playing(pool: PgPool) {
    let asr = FakeAsr::new(["第一句", "第二句"]);
    let tts = FakeTts::new(vec![0u8; LONG_REPLY_PCM_BYTES]);
    let r = direct_rig(
        pool,
        vec![Reply(vec![AI_QUESTION]), Reply(vec![AI_QUESTION])],
        asr.clone(),
        tts,
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;
    speak(&r, &mut tx).await;
    reply_completes(&mut rx).await;

    push_blip(&r.probs);
    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 34 + 39).await;

    assert_eq!(
        speech_events_until_transcript(&mut rx).await,
        ONE_REAL_UTTERANCE,
        "the blip must not be reported or transcribed"
    );
    assert_eq!(asr.calls.lock().unwrap().len(), 2);
}

#[sqlx::test]
async fn a_short_echo_does_not_cancel_a_reply_that_is_still_being_synthesized(pool: PgPool) {
    let asr = FakeAsr::new(["第一句", "打斷的話"]);
    let tts_gate = Arc::new(Notify::new());
    let tts = FakeTts::with_second_gate(vec![0u8; LONG_REPLY_PCM_BYTES], tts_gate);
    let r = direct_rig(
        pool,
        vec![
            Reply(vec![
                "你為什麼這樣覺得呢？可以再多說明一點嗎？<<<META>>>{\"question_type\":\"clarify\"}",
            ]),
            Reply(vec![AI_QUESTION]),
        ],
        asr,
        tts,
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;
    speak(&r, &mut tx).await;
    event_of_type(&mut rx, "response.output_audio.delta").await;

    push_blip(&r.probs);
    push_speech_only(&r.probs);
    send_append(&mut tx, 34 + 8).await;

    let mut seen = Vec::new();
    while seen.len() < 2 {
        let ev = next_event(&mut rx).await;
        let kind = ev["type"].as_str().unwrap().to_string();
        if kind.starts_with("input_audio_buffer.") || kind == "response.done" {
            seen.push(kind);
        }
    }
    assert_eq!(seen, ["input_audio_buffer.speech_started", "response.done"]);
    // 只有真正的插話開了一輪：下一個語音事件是它的結束，而不是另一次開口
    push_silence_only(&r.probs);
    send_append(&mut tx, 31).await;
    assert_eq!(
        speech_events_until_transcript(&mut rx).await,
        ONE_REAL_UTTERANCE[1..]
    );
}

#[sqlx::test]
async fn once_the_browser_stops_playing_a_short_utterance_is_heard_again(pool: PgPool) {
    let asr = FakeAsr::new(["第一句", "對"]);
    let tts = FakeTts::new(vec![0u8; LONG_REPLY_PCM_BYTES]);
    let r = direct_rig(
        pool,
        vec![Reply(vec![AI_QUESTION]), Reply(vec![AI_QUESTION])],
        asr,
        tts,
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;
    speak(&r, &mut tx).await;
    reply_completes(&mut rx).await;

    tx.send(WsMsg::Text(
        json!({"type": "response.cancel"}).to_string().into(),
    ))
    .await
    .unwrap();
    push_blip(&r.probs);
    send_append(&mut tx, 34).await;

    assert_eq!(
        speech_events_until_transcript(&mut rx).await,
        ONE_REAL_UTTERANCE
    );
}

#[sqlx::test]
async fn abandon_before_output_cancels_ai_refunds_quota_and_rejoins_next_turn(pool: PgPool) {
    let (_gate_tx, gate_rx) = tokio::sync::watch::channel(false);
    let asr = FakeAsr::new(["SECRETSPEECH第一句", "接著說的第二句"]);
    let tts = FakeTts::new(vec![1u8; 4800]);
    let r = direct_rig(
        pool.clone(),
        vec![
            Gated(vec!["不該出現的回覆"], gate_rx),
            Reply(vec![
                "那你覺得原因在哪裡？<<<META>>>{\"question_type\":\"clarify\"}",
            ]),
        ],
        asr,
        tts,
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;

    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );

    // 第一輪：說完，AI 卡在未吐出任何字（Gated）
    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "response.created" {
            break;
        }
    }
    wait_until_ai_called(&r.ai, 1).await;

    // 學生在 AI 還沒出字前開口打斷
    push_speech_only(&r.probs);
    send_append(&mut tx, 8).await;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "response.done" {
            assert_eq!(ev["response"]["status"], "cancelled");
            break;
        }
    }

    // 完成第二句：應走 rejoin_message（回合數不加、第一輪額度已退回）
    push_silence_only(&r.probs);
    send_append(&mut tx, 31).await;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "response.done" {
            assert_eq!(ev["response"]["status"], "completed");
            break;
        }
    }

    let detail = json_body(
        send(
            &r.app,
            get(&format!("/api/conversations/{conv}"), Some(&a.student)),
        )
        .await,
    )
    .await;
    assert_eq!(
        detail["turn_count"], 1,
        "rejoined turn must not double-count"
    );
    let student_msgs: Vec<&Value> = detail["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "student")
        .collect();
    assert_eq!(student_msgs.len(), 2);

    let usage = json_body(send(&r.app, get("/api/me/usage", Some(&a.student))).await).await;
    assert_eq!(
        usage["used"], 1,
        "abandoned first reply must refund AI quota"
    );
}

#[sqlx::test]
async fn patch_dialog_overlap_defers_reply_until_student_stops_speaking(pool: PgPool) {
    let asr_gate = Arc::new(Notify::new());
    let asr = FakeAsr::gated(asr_gate.clone(), ["第一句", "第二句"]);
    let tts = FakeTts::new(vec![1u8; 4800]);
    let r = direct_rig(
        pool.clone(),
        vec![Reply(vec![
            "綜合起來看你認為呢？<<<META>>>{\"question_type\":\"clarify\"}",
        ])],
        asr.clone(),
        tts,
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;

    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );

    // 送出第一句（ASR 會卡在 asr_gate）
    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "input_audio_buffer.speech_stopped" {
            break;
        }
    }

    // 在第一句 ASR 完成前，學生已經開始說第二句（is_speaking == true）
    push_speech_only(&r.probs);
    send_append(&mut tx, 8).await;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "input_audio_buffer.speech_started" {
            break;
        }
    }

    // 放行第一句 ASR：前端收到字幕，但因仍在說話，AI 不可開回覆
    asr_gate.notify_one();
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "conversation.item.input_audio_transcription.completed" {
            assert_eq!(ev["transcript"], "第一句");
            break;
        }
    }
    assert_eq!(
        r.ai.request_count(),
        0,
        "must defer reply while student is still speaking"
    );

    // 第二句說完：兩句合併成同一輪打開回覆
    push_silence_only(&r.probs);
    send_append(&mut tx, 31).await;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "response.done" {
            assert_eq!(ev["response"]["status"], "completed");
            break;
        }
    }

    assert_eq!(r.ai.request_count(), 1);
    let req = r.ai.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(req.messages.last().unwrap().content, "第一句 第二句");
}

#[sqlx::test]
async fn maintenance_mode_blocks_new_turn_mid_session(pool: PgPool) {
    let asr = FakeAsr::new(["維護後說的話"]);
    let tts = FakeTts::new(vec![1u8; 4800]);
    let r = direct_rig(
        pool.clone(),
        vec![Reply(vec!["不應呼叫 AI"])],
        asr,
        tts,
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;

    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );

    let res = send(
        &r.app,
        json_req(
            "PUT",
            "/api/admin/maintenance",
            Some(&a.admin),
            Some(json!({"enabled": true})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "socrates.turn.failed" {
            assert_eq!(ev["code"], "submit_failed");
            break;
        }
    }
    assert_eq!(r.ai.request_count(), 0);
}

#[sqlx::test]
async fn direct_voice_enforces_auth_csrf_single_session_and_max_sessions_cap(pool: PgPool) {
    let asr = FakeAsr::new([]);
    let tts = FakeTts::new(vec![]);
    let r = direct_rig(pool.clone(), vec![], asr, tts, Some(1), false);
    let a = seed_actors(&r.app).await;
    let other = add_student(&r.app, &a, "other-student", "other@example.test").await;
    let conv = start_conversation(&r.app, &a).await;
    let act = published_activity_with_topic(&r.app, &a, "電車難題").await;
    let conv_other = start_from_activity(&r.app, &other, &act).await;

    assert_eq!(
        send(
            &r.app,
            get(&format!("/api/conversations/{conv}/voice"), None)
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let bad_origin = axum::http::Request::builder()
        .uri(format!("/api/conversations/{conv}/voice"))
        .header(http_header::COOKIE, a.student.as_str())
        .header(http_header::ORIGIN, "https://evil.example")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(
        send(&r.app, bad_origin).await.status(),
        StatusCode::FORBIDDEN
    );

    let port = spawn_server(r.app.clone()).await;
    let (_tx1, mut rx1) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx1).await["type"],
        "sglang.input_audio.accepted"
    );

    // 同一學生不得開第二場（409 voice_session_active）
    let mut dup_req = format!("ws://127.0.0.1:{port}/api/conversations/{conv}/voice")
        .into_client_request()
        .unwrap();
    dup_req
        .headers_mut()
        .insert(header::COOKIE, a.student.parse().unwrap());
    dup_req
        .headers_mut()
        .insert(header::ORIGIN, APP_URL.parse().unwrap());
    let dup_err = tokio_tungstenite::connect_async(dup_req).await.unwrap_err();
    assert!(
        format!("{dup_err}").contains("409"),
        "expected 409 conflict: {dup_err}"
    );

    // 超過 VOICE_MAX_SESSIONS = 1：另一位學生收到 503 voice_unavailable
    let mut cap_req = format!("ws://127.0.0.1:{port}/api/conversations/{conv_other}/voice")
        .into_client_request()
        .unwrap();
    cap_req
        .headers_mut()
        .insert(header::COOKIE, other.parse().unwrap());
    cap_req
        .headers_mut()
        .insert(header::ORIGIN, APP_URL.parse().unwrap());
    let cap_err = tokio_tungstenite::connect_async(cap_req).await.unwrap_err();
    assert!(
        format!("{cap_err}").contains("503"),
        "expected 503 unavailable: {cap_err}"
    );
}

/// 瀏覽器沒正常關閉連線（網路切換、休眠）時，伺服器收不到 Close。沒有存活偵測的話，那一場會一直占著
/// 「一位學生一場」的名額，學生重新連線只會收到 409。
#[sqlx::test]
async fn a_client_that_went_silent_is_dropped_so_the_student_can_reconnect(pool: PgPool) {
    let r = rig_with_idle_timeout(
        pool,
        vec![],
        FakeAsr::new([]),
        FakeTts::new(vec![]),
        None,
        false,
        Some(Duration::from_millis(300)),
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let port = spawn_server(r.app.clone()).await;

    let (_silent_tx, mut silent_rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut silent_rx).await["type"],
        "sglang.input_audio.accepted"
    );
    // 伺服器收掉這一場：先釋放名額再送 Close，所以看到結束就代表名額已經空出來
    timeout(Duration::from_secs(10), async {
        while let Some(Ok(frame)) = silent_rx.next().await {
            if matches!(frame, WsMsg::Close(_)) {
                break;
            }
        }
    })
    .await
    .expect("the idle session was never closed");

    let (_tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );
}

#[sqlx::test]
async fn ended_turn_speaks_localized_closing_and_classroom_ai_error_propagates(pool: PgPool) {
    // 1) 到達 max_turns：直接唸出英文結語
    let asr = FakeAsr::new(["Final remark"]);
    let tts = FakeTts::new(vec![1u8; 4800]);
    let r = direct_rig(pool.clone(), vec![], asr, tts.clone(), None, false);
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let conv_id: Uuid = conv.parse().unwrap();
    sqlx::query("UPDATE conversations SET language = 'en', turn_count = $2 WHERE id = $1")
        .bind(conv_id)
        .bind(r.state.config.max_turns as i32 - 1)
        .execute(&pool)
        .await
        .unwrap();

    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );

    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    let mut spoken_text = String::new();
    loop {
        let ev = next_event(&mut rx).await;
        match ev["type"].as_str().unwrap() {
            "response.output_text.delta" => spoken_text.push_str(ev["delta"].as_str().unwrap()),
            "response.done" => {
                assert_eq!(ev["response"]["status"], "completed");
                break;
            }
            _ => {}
        }
    }
    assert_eq!(spoken_text, ended_reply("en"));
    assert_eq!(tts.calls.lock().unwrap()[0].1, "en");
    tx.close().await.unwrap();

    // 2) classroom_ai_routing = true 且教師無 key：送 socrates.turn.failed { code: classroom_ai_unavailable }
    let asr2 = FakeAsr::new(["請問"]);
    let tts2 = FakeTts::new(vec![1u8; 4800]);
    let r2 = direct_rig(
        pool.clone(),
        vec![Reply(vec!["nope"])],
        asr2,
        tts2,
        None,
        true,
    );
    let port2 = spawn_server(r2.app.clone()).await;
    let conv2 = start_conversation(&r2.app, &a).await;
    let (mut tx2, mut rx2) = connect_voice(port2, &conv2, &a.student).await;
    assert_eq!(
        next_event(&mut rx2).await["type"],
        "sglang.input_audio.accepted"
    );
    push_speech_and_silence(&r2.probs);
    send_append(&mut tx2, 39).await;
    loop {
        let ev = next_event(&mut rx2).await;
        if ev["type"] == "socrates.turn.failed" {
            assert_eq!(ev["code"], "classroom_ai_unavailable");
            break;
        }
    }
    assert_eq!(r2.ai.request_count(), 0);
    assert_eq!(
        turn_failure_count(&r2, &a, "classroom_ai_unavailable").await,
        1,
        "the code already on the wire is also the metric reason"
    );
}

// ---------- socrates.turn.failed 的原因碼與失敗計數（後台可觀測） ----------

/// 連上語音、說一段話，回傳第一個 `socrates.turn.failed` 事件。
async fn first_turn_failure(r: &Rig, a: &Actors) -> Value {
    let conv = start_conversation(&r.app, a).await;
    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );
    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "socrates.turn.failed" {
            return ev;
        }
    }
}

/// `/api/admin/metrics` 裡 `socrates_voice_turn_failures_total{reason="…"}` 的值；沒出現就是 0。
async fn turn_failure_count(r: &Rig, a: &Actors, reason: &str) -> u64 {
    let res = send(&r.app, get("/api/admin/metrics", Some(&a.admin))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let needle = format!("socrates_voice_turn_failures_total{{reason=\"{reason}\"}} ");
    text_body(res)
        .await
        .lines()
        .find_map(|l| l.strip_prefix(&needle).map(|v| v.trim().parse().unwrap()))
        .unwrap_or(0)
}

#[sqlx::test]
async fn vad_failure_reports_vad_failed_and_counts_it(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![],
        FakeAsr::new([]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    r.vad_fail.store(true, Ordering::SeqCst);
    assert_eq!(turn_failure_count(&r, &a, "vad_failed").await, 0);

    let ev = first_turn_failure(&r, &a).await;

    assert_eq!(ev["code"], "vad_failed");
    assert_eq!(ev["recoverable"], true);
    assert_eq!(turn_failure_count(&r, &a, "vad_failed").await, 1);
    assert_eq!(r.ai.request_count(), 0);
}

#[sqlx::test]
async fn asr_failure_reports_asr_failed_and_counts_it(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![Reply(vec!["不應呼叫 AI"])],
        Arc::new(ErrAsr),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;

    let ev = first_turn_failure(&r, &a).await;

    assert_eq!(ev["code"], "asr_failed");
    assert_eq!(
        ev["recoverable"], true,
        "one lost utterance must not end the session"
    );
    assert_eq!(turn_failure_count(&r, &a, "asr_failed").await, 1);
    assert_eq!(r.ai.request_count(), 0, "failed before the AI is called");
}

#[sqlx::test]
async fn submit_failure_reports_submit_failed_and_counts_it(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![Reply(vec!["不應呼叫 AI"])],
        FakeAsr::new(["維護中說的話"]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );
    // 會話已建立之後才開維護模式（維護中連建立對話都會被擋）
    let res = send(
        &r.app,
        json_req(
            "PUT",
            "/api/admin/maintenance",
            Some(&a.admin),
            Some(json!({"enabled": true})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    let ev = loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "socrates.turn.failed" {
            break ev;
        }
    };

    assert_eq!(ev["code"], "submit_failed");
    assert_eq!(turn_failure_count(&r, &a, "submit_failed").await, 1);
}

#[sqlx::test]
async fn ai_failure_reports_ai_failed_and_counts_it(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![Fail, Fail],
        FakeAsr::new(["請回答"]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;

    let ev = first_turn_failure(&r, &a).await;

    assert_eq!(ev["code"], "ai_failed");
    assert_eq!(ev["recoverable"], true);
    assert_eq!(turn_failure_count(&r, &a, "ai_failed").await, 1);
}

#[sqlx::test]
async fn tts_failure_reports_tts_failed_and_counts_it(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![Reply(vec![
            "你為什麼這樣認為？<<<META>>>{\"question_type\":\"clarify\"}",
        ])],
        FakeAsr::new(["我認為應該拉桿"]),
        Arc::new(ErrTts),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;

    let ev = first_turn_failure(&r, &a).await;

    assert_eq!(ev["code"], "tts_failed");
    assert_eq!(ev["recoverable"], true);
    assert_eq!(turn_failure_count(&r, &a, "tts_failed").await, 1);
}

// ---------- 單次失敗不結束會話：辨識重試、空結果、依序、可恢復的失敗 ----------

/// 依呼叫順序回傳預先排好的辨識結果（用完回傳空字串）。第 0 次呼叫可以先卡在閘門，
/// 第 1 次呼叫完成時通知 `second_done`，讓測試知道後面的句子已經先辨識完。
struct ScriptedAsr {
    script: Vec<Result<&'static str, VoiceBackendError>>,
    next: std::sync::atomic::AtomicUsize,
    first_gate: Mutex<Option<Arc<Notify>>>,
    second_done: Arc<Notify>,
}

impl ScriptedAsr {
    fn new(script: Vec<Result<&'static str, VoiceBackendError>>) -> Arc<Self> {
        Arc::new(Self {
            script,
            next: std::sync::atomic::AtomicUsize::new(0),
            first_gate: Mutex::new(None),
            second_done: Arc::new(Notify::new()),
        })
    }

    fn with_first_gate(
        script: Vec<Result<&'static str, VoiceBackendError>>,
        gate: Arc<Notify>,
    ) -> Arc<Self> {
        let asr = Self::new(script);
        *asr.first_gate.lock().unwrap() = Some(gate);
        asr
    }

    fn calls(&self) -> usize {
        self.next.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl RealtimeAsr for ScriptedAsr {
    async fn transcribe(&self, _wav: Vec<u8>, _lang: &str) -> Result<String, VoiceBackendError> {
        let i = self.next.fetch_add(1, Ordering::SeqCst);
        if i == 0 {
            let gate = self.first_gate.lock().unwrap().take();
            if let Some(gate) = gate {
                gate.notified().await;
            }
        }
        let result = self
            .script
            .get(i)
            .cloned()
            .unwrap_or(Ok(""))
            .map(String::from);
        if i == 1 {
            self.second_done.notify_one();
        }
        result
    }
}

type VoiceTx = futures_util::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    WsMsg,
>;
type VoiceRx = futures_util::stream::SplitStream<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
>;

/// 連上、等伺服器就緒。
async fn ready_session(r: &Rig, a: &Actors, conv: &str) -> (VoiceTx, VoiceRx) {
    let port = spawn_server(r.app.clone()).await;
    let (tx, mut rx) = connect_voice(port, conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );
    (tx, rx)
}

/// 說一句完整的話（開口、收尾）。
async fn speak(r: &Rig, tx: &mut VoiceTx) {
    push_speech_and_silence(&r.probs);
    send_append(tx, 39).await;
}

/// 讀事件直到指定類型出現，回傳該事件。
async fn event_of_type(rx: &mut VoiceRx, kind: &str) -> Value {
    loop {
        let ev = next_event(rx).await;
        if ev["type"] == kind {
            return ev;
        }
    }
}

/// 讀事件直到這一輪回覆完成（`response.done`），途中不得出現失敗事件。
async fn reply_completes(rx: &mut VoiceRx) {
    loop {
        let ev = next_event(rx).await;
        assert_ne!(
            ev["type"], "socrates.turn.failed",
            "unexpected failure: {ev}"
        );
        if ev["type"] == "response.done" {
            assert_eq!(ev["response"]["status"], "completed");
            return;
        }
    }
}

const AI_QUESTION: &str = "你為什麼這樣認為？<<<META>>>{\"question_type\":\"clarify\"}";

#[sqlx::test]
async fn transient_asr_errors_are_retried_and_the_utterance_is_still_delivered(pool: PgPool) {
    let asr = ScriptedAsr::new(vec![
        Err(VoiceBackendError::ServerError),
        Err(VoiceBackendError::Unreachable),
        Ok("重試之後才辨識出來"),
    ]);
    let r = direct_rig(
        pool,
        vec![Reply(vec![AI_QUESTION])],
        asr.clone(),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    speak(&r, &mut tx).await;
    let heard = event_of_type(
        &mut rx,
        "conversation.item.input_audio_transcription.completed",
    )
    .await;
    assert_eq!(heard["transcript"], "重試之後才辨識出來");
    reply_completes(&mut rx).await;

    assert_eq!(asr.calls(), 3, "two transient failures, then success");
    assert_eq!(r.ai.request_count(), 1);
    assert_eq!(turn_failure_count(&r, &a, "asr_failed").await, 0);
}

#[sqlx::test]
async fn a_request_the_asr_rejects_is_not_retried_and_the_session_survives(pool: PgPool) {
    let asr = ScriptedAsr::new(vec![Err(VoiceBackendError::Failed), Ok("第二次說的話")]);
    let r = direct_rig(
        pool,
        vec![Reply(vec![AI_QUESTION])],
        asr.clone(),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    speak(&r, &mut tx).await;
    let failed = event_of_type(&mut rx, "socrates.turn.failed").await;
    assert_eq!(failed["code"], "asr_failed");
    assert_eq!(failed["recoverable"], true);
    assert_eq!(asr.calls(), 1, "a rejected request is not retried");
    assert_eq!(turn_failure_count(&r, &a, "asr_failed").await, 1);

    // 同一場會話繼續：下一句照常辨識、送給 AI
    speak(&r, &mut tx).await;
    let heard = event_of_type(
        &mut rx,
        "conversation.item.input_audio_transcription.completed",
    )
    .await;
    assert_eq!(heard["transcript"], "第二次說的話");
    reply_completes(&mut rx).await;
    assert_eq!(r.ai.request_count(), 1);
}

#[sqlx::test]
async fn an_empty_transcript_is_reported_so_the_browser_leaves_transcribing(pool: PgPool) {
    let asr = ScriptedAsr::new(vec![Ok("   "), Ok("接著說的話")]);
    let r = direct_rig(
        pool,
        vec![Reply(vec![AI_QUESTION])],
        asr,
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    speak(&r, &mut tx).await;
    let discarded = event_of_type(&mut rx, "socrates.turn.discarded").await;
    assert_eq!(discarded["reason"], "empty_transcript");
    assert_eq!(r.ai.request_count(), 0);

    speak(&r, &mut tx).await;
    let heard = event_of_type(
        &mut rx,
        "conversation.item.input_audio_transcription.completed",
    )
    .await;
    assert_eq!(heard["transcript"], "接著說的話");
    reply_completes(&mut rx).await;
}

#[sqlx::test]
async fn transcripts_reach_the_ai_in_the_order_they_were_spoken(pool: PgPool) {
    let gate = Arc::new(Notify::new());
    let asr = ScriptedAsr::with_first_gate(vec![Ok("先說的那句"), Ok("後說的那句")], gate.clone());
    let r = direct_rig(
        pool,
        vec![Reply(vec![AI_QUESTION])],
        asr.clone(),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    // 第一句的辨識卡住；第二句說完並且先辨識完
    speak(&r, &mut tx).await;
    event_of_type(&mut rx, "input_audio_buffer.speech_stopped").await;
    speak(&r, &mut tx).await;
    event_of_type(&mut rx, "input_audio_buffer.speech_stopped").await;
    timeout(Duration::from_secs(5), asr.second_done.notified())
        .await
        .expect("the second utterance should be recognized first");

    // 放行第一句：字幕仍要先是第一句、再是第二句，AI 看到的也是這個順序
    gate.notify_one();
    let first = event_of_type(
        &mut rx,
        "conversation.item.input_audio_transcription.completed",
    )
    .await;
    let second = event_of_type(
        &mut rx,
        "conversation.item.input_audio_transcription.completed",
    )
    .await;
    assert_eq!(first["transcript"], "先說的那句");
    assert_eq!(second["transcript"], "後說的那句");
    reply_completes(&mut rx).await;
    let req = r.ai.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(
        req.messages.last().unwrap().content,
        "先說的那句 後說的那句"
    );
}

/// 對話裡訊息的角色，由舊到新。
async fn message_roles(pool: &PgPool, conv: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT role FROM messages WHERE conversation_id = $1::uuid ORDER BY seq")
        .bind(conv)
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn an_ai_failure_keeps_the_session_and_the_next_utterance_joins_the_unanswered_message(
    pool: PgPool,
) {
    let r = direct_rig(
        pool.clone(),
        vec![Fail, Fail, Reply(vec![AI_QUESTION])],
        ScriptedAsr::new(vec![Ok("第一句會失敗"), Ok("第二句補上")]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    speak(&r, &mut tx).await;
    let failed = event_of_type(&mut rx, "socrates.turn.failed").await;
    assert_eq!(failed["code"], "ai_failed");
    assert_eq!(failed["recoverable"], true);

    speak(&r, &mut tx).await;
    reply_completes(&mut rx).await;

    // 兩句都存成學生訊息（同一回合），然後才是 AI 的回覆；沒有被「上一則還沒回覆」擋下
    let roles = message_roles(&pool, &conv).await;
    let tail: Vec<&str> = roles.iter().rev().take(3).map(String::as_str).collect();
    assert_eq!(tail, ["ai", "student", "student"]);
    assert_eq!(turn_failure_count(&r, &a, "submit_failed").await, 0);
}

#[sqlx::test]
async fn a_tts_failure_keeps_the_session(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![Reply(vec![AI_QUESTION])],
        ScriptedAsr::new(vec![Ok("請回答")]),
        Arc::new(ErrTts),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    speak(&r, &mut tx).await;
    let failed = event_of_type(&mut rx, "socrates.turn.failed").await;
    assert_eq!(failed["code"], "tts_failed");
    assert_eq!(failed["recoverable"], true);

    // 會話還開著：再送一段音訊，伺服器照樣回應事件（這裡是開口偵測）
    push_speech_only(&r.probs);
    send_append(&mut tx, 8).await;
    event_of_type(&mut rx, "input_audio_buffer.speech_started").await;
}

#[sqlx::test]
async fn a_reconnect_after_a_failed_turn_joins_the_unanswered_message(pool: PgPool) {
    let r = direct_rig(
        pool.clone(),
        vec![Fail, Fail, Reply(vec![AI_QUESTION])],
        ScriptedAsr::new(vec![Ok("連線前說的"), Ok("重連後補的")]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    speak(&r, &mut tx).await;
    assert_eq!(
        event_of_type(&mut rx, "socrates.turn.failed").await["code"],
        "ai_failed"
    );
    // 正常結束這一場：伺服器先釋放名額才送 Close，看到 Close 之後才重連
    tx.send(WsMsg::Close(None)).await.unwrap();
    while let Some(Ok(frame)) = rx.next().await {
        if matches!(frame, WsMsg::Close(_)) {
            break;
        }
    }

    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;
    speak(&r, &mut tx).await;
    reply_completes(&mut rx).await;
    assert_eq!(turn_failure_count(&r, &a, "submit_failed").await, 0);
    let roles = message_roles(&pool, &conv).await;
    let tail: Vec<&str> = roles.iter().rev().take(3).map(String::as_str).collect();
    assert_eq!(tail, ["ai", "student", "student"]);
}

#[sqlx::test]
async fn a_single_vad_error_recovers_but_repeated_ones_end_the_session(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![],
        FakeAsr::new([]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    r.vad_fail.store(true, Ordering::SeqCst);
    send_append(&mut tx, 1).await;
    let first = event_of_type(&mut rx, "socrates.turn.failed").await;
    assert_eq!(first["code"], "vad_failed");
    assert_eq!(first["recoverable"], true);

    // 偵測器換新後恢復正常，連續失敗次數歸零
    r.vad_fail.store(false, Ordering::SeqCst);
    push_speech_only(&r.probs);
    send_append(&mut tx, 8).await;
    event_of_type(&mut rx, "input_audio_buffer.speech_started").await;

    // 一直失敗：第三次連續失敗不再恢復
    r.vad_fail.store(true, Ordering::SeqCst);
    for _ in 0..3 {
        send_append(&mut tx, 1).await;
    }
    let mut last = Value::Null;
    let mut saw_close = false;
    while let Some(Ok(frame)) = rx.next().await {
        match frame {
            WsMsg::Text(raw) => last = serde_json::from_str(&raw).unwrap(),
            WsMsg::Close(_) => {
                saw_close = true;
                break;
            }
            _ => {}
        }
    }
    assert!(saw_close, "the session ends after repeated VAD failures");
    assert_eq!(last["code"], "vad_failed");
    assert!(
        last.get("recoverable").is_none(),
        "the last failure is fatal"
    );
}

/// `/api/admin/metrics` 裡 `socrates_voice_turn_funnel_total{stage="…"}` 的值；沒出現就是 0。
async fn funnel_count(r: &Rig, a: &Actors, stage: &str) -> u64 {
    let res = send(&r.app, get("/api/admin/metrics", Some(&a.admin))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let needle = format!("socrates_voice_turn_funnel_total{{stage=\"{stage}\"}} ");
    text_body(res)
        .await
        .lines()
        .find_map(|l| l.strip_prefix(&needle).map(|v| v.trim().parse().unwrap()))
        .unwrap_or(0)
}

#[sqlx::test]
async fn the_funnel_counts_how_far_each_utterance_got(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![Reply(vec![AI_QUESTION])],
        ScriptedAsr::new(vec![Ok(""), Ok("真正說的話")]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    // 第一句辨識不出內容；第二句一路送到 AI
    speak(&r, &mut tx).await;
    event_of_type(&mut rx, "socrates.turn.discarded").await;
    speak(&r, &mut tx).await;
    reply_completes(&mut rx).await;

    assert_eq!(funnel_count(&r, &a, "speech_detected").await, 2);
    assert_eq!(funnel_count(&r, &a, "asr_requested").await, 2);
    assert_eq!(funnel_count(&r, &a, "empty_transcript").await, 1);
    assert_eq!(funnel_count(&r, &a, "transcribed").await, 1);
    assert_eq!(funnel_count(&r, &a, "delivered").await, 1);
    assert_eq!(funnel_count(&r, &a, "too_short").await, 0);
}

#[derive(Clone, Default)]
struct CapturedLogs(Arc<Mutex<Vec<u8>>>);
struct LogSink(Arc<Mutex<Vec<u8>>>);

impl io::Write for LogSink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for CapturedLogs {
    type Writer = LogSink;
    fn make_writer(&'a self) -> Self::Writer {
        LogSink(self.0.clone())
    }
}

#[sqlx::test]
async fn direct_voice_never_writes_raw_audio_to_logs_or_db(pool: PgPool) {
    let sentinel = format!("DIRECT_AUDIO_SENTINEL_{}", Uuid::new_v4().simple());
    let logs = CapturedLogs::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_writer(logs.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .finish(),
    );

    let asr = FakeAsr::new(["你好"]);
    let tts = FakeTts::new(vec![1u8; 4800]);
    let r = direct_rig(
        pool.clone(),
        vec![Reply(vec![
            "為什麼？<<<META>>>{\"question_type\":\"clarify\"}",
        ])],
        asr,
        tts,
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );

    let mut raw_audio = sentinel.as_bytes().to_vec();
    raw_audio.resize(39 * VAD_CHUNK * 2, 0);
    push_speech_and_silence(&r.probs);
    tx.send(WsMsg::Text(
        json!({
            "type": "input_audio_buffer.append",
            "event_id": "sentinel",
            "audio": STANDARD.encode(&raw_audio),
        })
        .to_string()
        .into(),
    ))
    .await
    .unwrap();

    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "response.done" {
            break;
        }
    }
    tx.close().await.unwrap();

    let log_str = String::from_utf8_lossy(&logs.0.lock().unwrap()).into_owned();
    assert!(
        !log_str.contains(&sentinel),
        "audio sentinel leaked into logs"
    );
    let msg_count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages WHERE content LIKE $1")
        .bind(format!("%{sentinel}%"))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(msg_count, 0);
}

#[sqlx::test]
async fn voice_follows_the_interface_language_sent_when_it_starts(pool: PgPool) {
    let asr = FakeAsr::new(["I think we should pull the lever."]);
    let tts = FakeTts::new(vec![1u8; 4800]);
    let r = direct_rig(
        pool.clone(),
        vec![Reply(vec![
            "Why do numbers decide moral value? ",
            "What if one were family?<<<META>>>{\"question_type\":\"counter\"}",
        ])],
        asr.clone(),
        tts.clone(),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice_in(port, &conv, &a.student, Some("en")).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );
    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    loop {
        if next_event(&mut rx).await["type"] == "response.done" {
            break;
        }
    }

    let language: String = sqlx::query_scalar("SELECT language FROM conversations WHERE id = $1")
        .bind(conv.parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(language, "en");
    assert_eq!(asr.calls.lock().unwrap()[0].1, "en");
    assert!(
        tts.calls
            .lock()
            .unwrap()
            .iter()
            .all(|(_, lang)| lang == "en")
    );
    let prompt = r.ai.requests.lock().unwrap()[0].system.clone();
    assert!(prompt.starts_with("You are Socrates"), "{prompt}");
}

#[sqlx::test]
async fn voice_rejects_an_unsupported_language(pool: PgPool) {
    let r = direct_rig(
        pool,
        vec![],
        FakeAsr::new([]),
        FakeTts::new(vec![]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let res = send(
        &r.app,
        get(
            &format!("/api/conversations/{conv}/voice?language=fr"),
            Some(&a.student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_language");
}

// ---------- 已經顯示在畫面上、卻沒能開始這一輪的發言不能在重整後消失 ----------

async fn student_messages(pool: &PgPool, conv: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT content FROM messages
         WHERE conversation_id = $1::uuid AND role = 'student' ORDER BY seq",
    )
    .bind(conv)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// 輪詢到資料庫裡有 `n` 則學生訊息為止，回傳內容。
async fn wait_until_student_messages(pool: &PgPool, conv: &str, n: usize) -> Vec<String> {
    for _ in 0..500 {
        let saved = student_messages(pool, conv).await;
        if saved.len() >= n {
            return saved;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    student_messages(pool, conv).await
}

#[sqlx::test]
async fn an_utterance_refused_after_a_failed_turn_is_saved_so_a_reload_keeps_it(pool: PgPool) {
    // 語音會話已連線（last_reply_unheard = false）時，同一場對話從文字端送出訊息且 AI 失敗，
    // 留下還沒回覆的學生訊息；這時在語音裡說話會被 submit_failed（unanswered_message）拒收，
    // 但這句話已經顯示在畫面上，必須存下來讓重整後還在。
    let r = direct_rig(
        pool.clone(),
        vec![Fail, Fail],
        FakeAsr::new(["第二句"]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    let res = send(
        &r.app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/messages"),
            Some(&a.student),
            Some(json!({"content": "第一句"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let _ = text_body(res).await;
    assert_eq!(student_messages(&pool, &conv).await, vec!["第一句"]);

    speak(&r, &mut tx).await;
    let mut shown = None;
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "conversation.item.input_audio_transcription.completed" {
            shown = ev["transcript"].as_str().map(String::from);
        }
        if ev["type"] == "socrates.turn.failed" {
            assert_eq!(ev["code"], "submit_failed");
            assert!(ev.get("recoverable").is_none());
            break;
        }
    }
    assert_eq!(shown.as_deref(), Some("第二句"));

    let saved = wait_until_student_messages(&pool, &conv, 2).await;
    assert_eq!(
        saved,
        vec!["第一句", "第二句"],
        "what the student saw must survive a reload"
    );
}

#[sqlx::test]
async fn an_utterance_still_waiting_for_the_student_to_finish_is_saved_when_the_session_ends(
    pool: PgPool,
) {
    let asr_gate = Arc::new(Notify::new());
    let r = direct_rig(
        pool.clone(),
        vec![Reply(vec!["不應呼叫 AI"])],
        FakeAsr::gated(asr_gate.clone(), ["第一句"]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );

    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    loop {
        if next_event(&mut rx).await["type"] == "input_audio_buffer.speech_stopped" {
            break;
        }
    }
    // 第一句還在辨識時，學生已開始說第二句，所以辨識完也不會開回覆
    push_speech_only(&r.probs);
    send_append(&mut tx, 8).await;
    loop {
        if next_event(&mut rx).await["type"] == "input_audio_buffer.speech_started" {
            break;
        }
    }
    asr_gate.notify_one();
    loop {
        let ev = next_event(&mut rx).await;
        if ev["type"] == "conversation.item.input_audio_transcription.completed" {
            assert_eq!(ev["transcript"], "第一句");
            break;
        }
    }
    assert_eq!(r.ai.request_count(), 0);

    // 還沒送出就離開（關頁面、斷線）
    tx.close().await.unwrap();

    let saved = wait_until_student_messages(&pool, &conv, 1).await;
    assert_eq!(saved, vec!["第一句"]);
    assert_eq!(r.ai.request_count(), 0, "saving must not start a reply");
}

#[sqlx::test]
async fn unsent_utterances_do_not_pile_up_without_a_limit(pool: PgPool) {
    let r = direct_rig(
        pool.clone(),
        (0..14).map(|_| Fail).collect(),
        FakeAsr::new(["一", "二", "三", "四", "五", "六", "七"]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;

    for _ in 0..5 {
        speak(&r, &mut tx).await;
        let failed = event_of_type(&mut rx, "socrates.turn.failed").await;
        assert_eq!(failed["code"], "ai_failed");
        assert_eq!(failed["recoverable"], true);
    }

    // 第六句超過未回覆上限：被拒（submit_failed）並結束會話，也不再存進資料庫
    speak(&r, &mut tx).await;
    let refused = event_of_type(&mut rx, "socrates.turn.failed").await;
    assert_eq!(refused["code"], "submit_failed");
    assert!(refused.get("recoverable").is_none());
    timeout(Duration::from_secs(5), async {
        while rx.next().await.is_some() {}
    })
    .await
    .expect("the server should close the refused session");

    // 重連後第七句一樣受限於上限
    let (mut tx, mut rx) = ready_session(&r, &a, &conv).await;
    speak(&r, &mut tx).await;
    let refused = event_of_type(&mut rx, "socrates.turn.failed").await;
    assert_eq!(refused["code"], "submit_failed");
    assert!(refused.get("recoverable").is_none());
    timeout(Duration::from_secs(5), async {
        while rx.next().await.is_some() {}
    })
    .await
    .expect("the server should close the refused session");

    assert_eq!(
        student_messages(&pool, &conv).await,
        vec!["一", "二", "三", "四", "五"],
        "at most five unanswered student messages are kept"
    );
}

#[sqlx::test]
async fn an_oversized_pending_utterance_is_not_saved(pool: PgPool) {
    let asr_gate = Arc::new(Notify::new());
    let too_long: &'static str = Box::leak("字".repeat(4001).into_boxed_str());
    let r = direct_rig(
        pool.clone(),
        vec![],
        FakeAsr::gated(asr_gate.clone(), [too_long]),
        FakeTts::new(vec![1u8; 4800]),
        None,
        false,
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let port = spawn_server(r.app.clone()).await;
    let (mut tx, mut rx) = connect_voice(port, &conv, &a.student).await;
    assert_eq!(
        next_event(&mut rx).await["type"],
        "sglang.input_audio.accepted"
    );

    push_speech_and_silence(&r.probs);
    send_append(&mut tx, 39).await;
    loop {
        if next_event(&mut rx).await["type"] == "input_audio_buffer.speech_stopped" {
            break;
        }
    }
    push_speech_only(&r.probs);
    send_append(&mut tx, 8).await;
    loop {
        if next_event(&mut rx).await["type"] == "input_audio_buffer.speech_started" {
            break;
        }
    }
    asr_gate.notify_one();
    loop {
        if next_event(&mut rx).await["type"]
            == "conversation.item.input_audio_transcription.completed"
        {
            break;
        }
    }
    tx.close().await.unwrap();
    // 伺服器存完（或決定不存）才會送出結束的 Close
    timeout(Duration::from_secs(5), async {
        while rx.next().await.is_some() {}
    })
    .await
    .expect("the server should close the session");

    assert!(student_messages(&pool, &conv).await.is_empty());
}
