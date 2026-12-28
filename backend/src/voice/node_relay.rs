//! 獨立語音節點（S-21）的本體端中繼。
//!
//! 瀏覽器仍說既有的語音事件（`input_audio_buffer.*`、`response.*`、`socrates.turn.*`），本體把它們
//! 翻成節點的會話協定（`docs/protocol.md`）。對話面的行為全部留在本體：送出訊息、併句、額度、
//! AI 回覆串流、聽到字數的保存、維護模式與字數限制。節點只看音訊與文字，不知道使用者與對話。

use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use axum::extract::ws::{Message as ClientFrame, WebSocket};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt;
use serde_json::{Value, json};
use tokio::{net::TcpStream, sync::mpsc, task::JoinHandle, time::Instant};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream,
    tungstenite::{
        self, Message as NodeFrame,
        client::IntoClientRequest,
        http::{HeaderValue, StatusCode, header},
    },
};
use uuid::Uuid;

use crate::{
    AppState,
    chat::reply::{Abandoned, ReplyText, begin_text_stream},
    chat::{MAX_MESSAGE_CHARS, Submitted, rejoin_message, save_unsent_message, submit_message},
    voice::cascade::{VoiceSession, record_heard},
    voice::nodes::CONNECT_TIMEOUT,
    voice::orchestrator::{
        AI_FAILED, AbortOnDrop, CLIENT_IDLE_TIMEOUT, MIN_REPLY_WAIT_ATTEMPTS, REPLY_WAIT_STEP,
        SOURCE, SUBMIT_FAILED, SessionLanguage, TTS_FAILED, ended_reply,
        ends_with_unanswered_student, funnel, iso_language, new_id, send_json, send_turn_discarded,
        send_turn_failed, send_turn_failed_recoverable,
    },
    voice::service_nodes::{NODE_PROTOCOL_VERSION, NodeToken, ServiceNode, SessionClaim},
};

pub(crate) type NodeSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// 連上節點後等 `session.ready` 的時間。
const READY_TIMEOUT: Duration = Duration::from_secs(3);
/// 這麼久檢查一次節點是否還在服務（停用或刪除後，進行中的場次最慢在這段時間內結束）。
const SERVING_CHECK: Duration = Duration::from_secs(2);
const CLASSROOM_UNAVAILABLE: &str = "classroom_ai_unavailable";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConnectError {
    /// 連不上或握手失敗：計入這個節點的不健康
    Unreachable,
    /// 節點回 503（場次已滿）：換一個，不影響健康判斷
    AtCapacity,
    /// 節點回 401（密鑰不符）：計入不健康，日誌提示檢查 `VOICE_NODE_TOKEN`
    Unauthorized,
}

/// 節點事件與語音漏斗階段的對應（節點不計數，由本體依事件彙總）。
/// `utterance.transcribed` 與 `utterance.discarded` 另有條件（例如辨識結果為空），在各自的分支記錄。
fn funnel_stage_for(event_type: &str) -> Option<&'static str> {
    match event_type {
        "speech.started" => Some(funnel::SPEECH_DETECTED),
        "speech.stopped" => Some(funnel::ASR_REQUESTED),
        "utterance.too_short" => Some(funnel::TOO_SHORT),
        _ => None,
    }
}

/// 連 `wss://` 節點用的 TLS 設定：與健康探測（reqwest）一樣信任系統根憑證，
/// 否則節點可能探測正常卻連不上。
fn tls_connector() -> Option<Connector> {
    static CONFIG: LazyLock<Option<Arc<ClientConfig>>> = LazyLock::new(|| {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .ok()?
            .with_platform_verifier()
            .ok()?;
        Some(Arc::new(builder.with_no_client_auth()))
    });
    CONFIG.clone().map(Connector::Rustls)
}

/// 連上節點並完成 `session.start`／`session.ready`。`token` 為 `Some` 時以 bearer 標頭送出。
async fn connect(
    node: &ServiceNode,
    iso_lang: &str,
    token: Option<&NodeToken>,
    insecure_http: bool,
) -> Result<NodeSocket, ConnectError> {
    let url = node
        .session_ws_url(insecure_http)
        .ok_or(ConnectError::Unreachable)?;
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| ConnectError::Unreachable)?;
    if let Some(token) = token {
        let value =
            HeaderValue::from_str(&token.authorization()).map_err(|_| ConnectError::Unreachable)?;
        request.headers_mut().insert(header::AUTHORIZATION, value);
    }
    // 關閉 Nagle：語音事件是小封包，否則每次都會多停頓約 40 ms（與節點端的 TCP_NODELAY 配對）
    let connected = tokio::time::timeout(
        CONNECT_TIMEOUT,
        tokio_tungstenite::connect_async_tls_with_config(request, None, true, tls_connector()),
    )
    .await;
    let (mut socket, _) = match connected {
        Ok(Ok(pair)) => pair,
        Ok(Err(tungstenite::Error::Http(res)))
            if res.status() == StatusCode::SERVICE_UNAVAILABLE =>
        {
            return Err(ConnectError::AtCapacity);
        }
        Ok(Err(tungstenite::Error::Http(res))) if res.status() == StatusCode::UNAUTHORIZED => {
            return Err(ConnectError::Unauthorized);
        }
        _ => return Err(ConnectError::Unreachable),
    };
    let start = json!({"type": "session.start", "v": NODE_PROTOCOL_VERSION, "language": iso_lang});
    if socket
        .send(NodeFrame::text(start.to_string()))
        .await
        .is_err()
    {
        return Err(ConnectError::Unreachable);
    }
    let ready = tokio::time::timeout(READY_TIMEOUT, async {
        while let Some(Ok(frame)) = socket.next().await {
            if let NodeFrame::Text(text) = frame
                && let Ok(event) = serde_json::from_str::<Value>(text.as_str())
            {
                match event["type"].as_str() {
                    Some("session.ready") => return true,
                    Some("error") => return false,
                    _ => {}
                }
            }
        }
        false
    })
    .await;
    match ready {
        Ok(true) => Ok(socket),
        _ => Err(ConnectError::Unreachable),
    }
}

/// 節點上回覆的文字與結束狀態，由 AI 串流的轉送任務送回會話迴圈。
enum Internal {
    Delta {
        reply: u32,
        text: String,
    },
    End {
        reply: u32,
    },
    Failed {
        reply: u32,
        code: Option<&'static str>,
    },
}

/// 正在進行的一則 AI 回覆。`node_id` 是送給節點的回覆編號。
struct Active {
    node_id: u32,
    response_id: String,
    item_id: String,
    had_output: bool,
    has_audio: bool,
    /// 已送出 `reply.cancel`，等節點回 `reply.heard` 之後才結束（對應瀏覽器的 `response.done`）。
    cancelling: bool,
    abandoned: Option<Abandoned>,
    /// 讀 AI 串流的任務；取消時放掉就停止。
    task: Option<AbortOnDrop<()>>,
}

fn spawn_pump(
    mut rx: mpsc::UnboundedReceiver<ReplyText>,
    reply: u32,
    out: mpsc::UnboundedSender<Internal>,
) -> JoinHandle<()> {
    tokio::spawn(crate::observability::diagnostics::inherit_request(
        async move {
            while let Some(item) = rx.recv().await {
                let event = match item {
                    ReplyText::Delta(text) => Internal::Delta { reply, text },
                    ReplyText::Failed(code) => {
                        let _ = out.send(Internal::Failed { reply, code });
                        return;
                    }
                };
                if out.send(event).is_err() {
                    return;
                }
            }
            let _ = out.send(Internal::End { reply });
        },
    ))
}

struct Relay {
    state: AppState,
    user: Uuid,
    conv_id: Uuid,
    conversation_lang: String,
    turn_lang: Option<String>,
    to_client: SplitSink<WebSocket, ClientFrame>,
    to_node: SplitSink<NodeSocket, NodeFrame>,
    internal_tx: mpsc::UnboundedSender<Internal>,
    active: Option<Active>,
    last_item_id: Option<String>,
    last_node_reply: Option<u32>,
    next_node_reply: u32,
    /// 上一則回覆學生沒聽到：下一句併進去（回合數不變）。
    last_reply_unheard: bool,
    /// 已辨識但還沒交給本體送出的發言（節點的 `turn.ready` 會把它們併成一輪）。
    pending: Vec<String>,
}

// S-21 permits repeated playback updates even after reply.done. Once the next
// reply starts, recording progress by conversation would modify the wrong turn.
fn apply_heard(latest: Option<u32>, reply: u32, chars: usize, unheard: &mut bool) -> bool {
    if latest != Some(reply) {
        return false;
    }
    *unheard = chars == 0;
    true
}

impl Relay {
    async fn browser(&mut self, value: Value) -> bool {
        send_json(&mut self.to_client, value).await.is_ok()
    }

    async fn node_send(&mut self, value: Value) -> bool {
        self.to_node
            .send(NodeFrame::text(value.to_string()))
            .await
            .is_ok()
    }

    fn next_reply(&mut self) -> u32 {
        let id = self.next_node_reply;
        self.next_node_reply = self.next_node_reply.wrapping_add(1);
        self.last_node_reply = Some(id);
        id
    }

    /// 打斷：送 `reply.cancel`，等節點回報聽到多少後才結束這一則（見 `heard`）。
    async fn cancel_active(&mut self) -> bool {
        let Some(active) = self.active.as_mut() else {
            return true;
        };
        if active.cancelling {
            return true;
        }
        active.cancelling = true;
        // 先停掉 AI 串流：沒有輸出就告訴 AI 不必再產生
        active.task = None;
        if !active.had_output
            && let Some(abandoned) = active.abandoned.take()
        {
            abandoned.notify_one();
        }
        let reply_id = active.node_id;
        self.node_send(json!({"type": "reply.cancel", "reply_id": reply_id}))
            .await
    }

    async fn save_unsent(&self, text: &str) {
        if let Err(e) = save_unsent_message(
            &self.state,
            self.user,
            self.conv_id,
            text,
            SOURCE,
            self.turn_lang.as_deref(),
        )
        .await
        {
            tracing::warn!(code = e.code, "could not save an unsent voice utterance");
        }
    }

    /// 學生聽到的字數：記進對話，並決定下一句是否要併進上一則。
    async fn heard(&mut self, reply_id: u32, chars: usize) -> bool {
        if !apply_heard(
            self.last_node_reply,
            reply_id,
            chars,
            &mut self.last_reply_unheard,
        ) {
            return true;
        }
        record_heard(&self.state, self.conv_id, chars).await;
        let finishing = self
            .active
            .as_ref()
            .is_some_and(|a| a.node_id == reply_id && a.cancelling);
        if !finishing {
            return true;
        }
        let Some(active) = self.active.take() else {
            return true;
        };
        self.browser(json!({
            "type": "response.done",
            "response": {"id": active.response_id, "status": "cancelled"},
        }))
        .await
    }

    async fn on_client(&mut self, text: &str) -> bool {
        let Ok(event) = serde_json::from_str::<Value>(text) else {
            return true;
        };
        match event["type"].as_str() {
            Some("input_audio_buffer.append") => {
                let Some(pcm) = event["audio"]
                    .as_str()
                    .and_then(|b64| STANDARD.decode(b64).ok())
                else {
                    return true;
                };
                self.to_node
                    .send(NodeFrame::Binary(pcm.into()))
                    .await
                    .is_ok()
            }
            Some("response.cancel") => self.cancel_active().await,
            Some("conversation.item.truncate") => {
                let target = event["item_id"].as_str();
                let Some(played_ms) = event["audio_end_ms"].as_f64() else {
                    return true;
                };
                let reply = match self.active.as_ref() {
                    Some(a) if target.is_none() || target == Some(a.item_id.as_str()) => {
                        Some(a.node_id)
                    }
                    _ if target.is_none() || target == self.last_item_id.as_deref() => {
                        self.last_node_reply
                    }
                    _ => None,
                };
                match reply {
                    Some(reply_id) => {
                        self.node_send(json!({
                            "type": "playback.position",
                            "reply_id": reply_id,
                            "played_ms": played_ms,
                        }))
                        .await
                    }
                    None => true,
                }
            }
            _ => true,
        }
    }

    async fn on_node_text(&mut self, text: &str) -> bool {
        let Ok(event) = serde_json::from_str::<Value>(text) else {
            return true;
        };
        let reply_id = event["reply_id"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok());
        if let Some(stage) = funnel_stage_for(event["type"].as_str().unwrap_or_default()) {
            self.state.metrics.record_voice_turn_stage(stage);
        }
        match event["type"].as_str() {
            Some("speech.started") => {
                if !self
                    .browser(json!({"type": "input_audio_buffer.speech_started"}))
                    .await
                {
                    return false;
                }
                self.cancel_active().await
            }
            Some("speech.stopped") => {
                self.browser(json!({"type": "input_audio_buffer.speech_stopped"}))
                    .await
            }
            Some("utterance.transcribed") => {
                let text = event["text"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if text.is_empty() {
                    return true;
                }
                self.state
                    .metrics
                    .record_voice_turn_stage(funnel::TRANSCRIBED);
                let item_id = new_id();
                if !self
                    .browser(json!({
                        "type": "conversation.item.input_audio_transcription.completed",
                        "item_id": item_id,
                        "transcript": text,
                    }))
                    .await
                {
                    return false;
                }
                // 瀏覽器還在等上一則回覆：先打斷（與內建協調器相同的對齊契約）
                if !self.cancel_active().await {
                    return false;
                }
                self.pending.push(text);
                true
            }
            Some("utterance.discarded") => {
                let reason = event["reason"].as_str().unwrap_or("empty_transcript");
                send_turn_discarded(&mut self.to_client, &self.state, reason).await
            }
            Some("turn.ready") => {
                let text = event["text"].as_str().unwrap_or_default().to_string();
                self.on_turn(text).await
            }
            Some("reply.heard") => match (reply_id, event["chars"].as_u64()) {
                (Some(id), Some(chars)) => self.heard(id, chars as usize).await,
                _ => true,
            },
            Some("reply.done") => {
                let Some(id) = reply_id else {
                    return true;
                };
                let finished = self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.node_id == id && !a.cancelling);
                if !finished {
                    return true;
                }
                let Some(active) = self.active.take() else {
                    return true;
                };
                self.last_reply_unheard = false;
                self.browser(json!({
                    "type": "response.done",
                    "response": {"id": active.response_id, "status": "completed"},
                }))
                .await
            }
            Some("reply.failed") => {
                let Some(id) = reply_id else {
                    return true;
                };
                let live = self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.node_id == id && !a.cancelling);
                if !live {
                    return true;
                }
                // 語音合成失敗：學生訊息已保存，會話還能用，請他再說一次
                if let Some(active) = self.active.take() {
                    if !active.has_audio {
                        self.last_reply_unheard = true;
                    }
                    drop(active);
                }
                send_turn_failed_recoverable(&mut self.to_client, &self.state, TTS_FAILED).await
            }
            Some("error") => {
                let code = event["code"].as_str().unwrap_or("unknown");
                if event["recoverable"].as_bool() == Some(true) {
                    send_turn_failed_recoverable(&mut self.to_client, &self.state, code).await
                } else {
                    send_turn_failed(&mut self.to_client, &self.state, code).await;
                    false
                }
            }
            _ => true,
        }
    }

    /// 節點送來的音訊：前 4 位元組是大端 `reply_id`，其後是 24 kHz PCM16。
    async fn on_node_binary(&mut self, bytes: &[u8]) -> bool {
        let Some((head, pcm)) = bytes.split_first_chunk::<4>() else {
            return true;
        };
        let reply_id = u32::from_be_bytes(*head);
        let event = match self.active.as_mut() {
            Some(a) if a.node_id == reply_id && !a.cancelling => {
                a.has_audio = true;
                json!({
                    "type": "response.output_audio.delta",
                    "response_id": a.response_id,
                    "item_id": a.item_id,
                    "delta": STANDARD.encode(pcm),
                })
            }
            _ => return true,
        };
        self.browser(event).await
    }

    /// 學生說完一輪：送出訊息並開始 AI 回覆（與內建協調器相同的對話面規則）。
    async fn on_turn(&mut self, text: String) -> bool {
        self.pending.clear();
        let content = text.trim().to_string();
        if content.is_empty() || content.chars().count() > MAX_MESSAGE_CHARS {
            send_turn_failed(&mut self.to_client, &self.state, SUBMIT_FAILED).await;
            return false;
        }
        // 打斷一定先於 turn.ready 到達（節點依序送出），這裡若還有殘留就直接放掉
        self.active = None;

        let max_attempts = ((self.state.config.ai_total_timeout.as_millis() as u32) / 25)
            .max(MIN_REPLY_WAIT_ATTEMPTS);
        let mut attempts = 0;
        let submitted = loop {
            if self.state.maintenance.is_on(&self.state.pool).await {
                send_turn_failed(&mut self.to_client, &self.state, SUBMIT_FAILED).await;
                return false;
            }
            let rejoined = if self.last_reply_unheard {
                rejoin_message(&self.state, self.user, self.conv_id, &content, SOURCE).await
            } else {
                Ok(None)
            };
            let result = match rejoined {
                Ok(Some(submitted)) => Ok(submitted),
                Ok(None) => {
                    submit_message(
                        &self.state,
                        self.user,
                        self.conv_id,
                        &content,
                        SOURCE,
                        self.turn_lang.as_deref(),
                        true,
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            match result {
                Ok(s) => break s,
                Err(e) if e.code == "reply_in_progress" && attempts < max_attempts => {
                    attempts += 1;
                    tokio::time::sleep(REPLY_WAIT_STEP).await;
                }
                Err(_) => {
                    self.save_unsent(&content).await;
                    send_turn_failed(&mut self.to_client, &self.state, SUBMIT_FAILED).await;
                    return false;
                }
            }
        };

        self.state
            .metrics
            .record_voice_turn_stage(funnel::DELIVERED);
        let response_id = new_id();
        let item_id = new_id();
        self.last_item_id = Some(item_id.clone());

        match submitted {
            Submitted::Ended(_) => {
                if !self
                    .browser(json!({"type": "response.created", "response": {"id": response_id}}))
                    .await
                {
                    return false;
                }
                let reply = self.next_reply();
                let fixed = ended_reply(&self.conversation_lang);
                if !self
                    .node_send(json!({"type": "reply.start", "reply_id": reply}))
                    .await
                    || !self
                        .node_send(json!({"type": "reply.text", "reply_id": reply, "delta": fixed}))
                        .await
                    || !self
                        .node_send(json!({"type": "reply.end", "reply_id": reply}))
                        .await
                {
                    return false;
                }
                let delta = json!({"type": "response.output_text.delta", "response_id": response_id, "delta": fixed});
                if !self.browser(delta).await {
                    return false;
                }
                self.active = Some(Active {
                    node_id: reply,
                    response_id,
                    item_id,
                    had_output: true,
                    has_audio: false,
                    cancelling: false,
                    abandoned: None,
                    task: None,
                });
                true
            }
            Submitted::Reply {
                conversation,
                first,
            } => {
                let (text_rx, abandoned) =
                    match begin_text_stream(self.state.clone(), self.user, *conversation, first)
                        .await
                    {
                        Ok(pair) => pair,
                        Err(e) => {
                            let code = if e.code == CLASSROOM_UNAVAILABLE {
                                CLASSROOM_UNAVAILABLE
                            } else {
                                AI_FAILED
                            };
                            send_turn_failed(&mut self.to_client, &self.state, code).await;
                            return false;
                        }
                    };
                if !self
                    .browser(json!({"type": "response.created", "response": {"id": response_id}}))
                    .await
                {
                    abandoned.notify_one();
                    return false;
                }
                let reply = self.next_reply();
                if !self
                    .node_send(json!({"type": "reply.start", "reply_id": reply}))
                    .await
                {
                    abandoned.notify_one();
                    return false;
                }
                let task = AbortOnDrop::new(spawn_pump(text_rx, reply, self.internal_tx.clone()));
                self.active = Some(Active {
                    node_id: reply,
                    response_id,
                    item_id,
                    had_output: false,
                    has_audio: false,
                    cancelling: false,
                    abandoned: Some(abandoned),
                    task: Some(task),
                });
                true
            }
        }
    }

    async fn on_internal(&mut self, event: Internal) -> bool {
        match event {
            Internal::Delta { reply, text } => {
                let response_id = match self.active.as_mut() {
                    Some(a) if a.node_id == reply && !a.cancelling => {
                        a.had_output = true;
                        a.response_id.clone()
                    }
                    _ => return true,
                };
                if !self
                    .node_send(json!({"type": "reply.text", "reply_id": reply, "delta": text}))
                    .await
                {
                    return false;
                }
                self.browser(json!({
                    "type": "response.output_text.delta",
                    "response_id": response_id,
                    "delta": text,
                }))
                .await
            }
            Internal::End { reply } => {
                let live = self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.node_id == reply && !a.cancelling);
                if !live {
                    return true;
                }
                self.node_send(json!({"type": "reply.end", "reply_id": reply}))
                    .await
            }
            Internal::Failed { reply, code } => {
                let live = self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.node_id == reply && !a.cancelling);
                if !live {
                    return true;
                }
                let Some(active) = self.active.take() else {
                    return true;
                };
                if !active.had_output
                    && let Some(abandoned) = active.abandoned.as_ref()
                {
                    abandoned.notify_one();
                }
                drop(active);
                // 讓節點停掉這一則（它會回 `reply.heard`，之後的處理與打斷相同）
                if !self
                    .node_send(json!({"type": "reply.cancel", "reply_id": reply}))
                    .await
                {
                    return false;
                }
                let code = code.unwrap_or(AI_FAILED);
                if matches!(code, AI_FAILED | TTS_FAILED) {
                    send_turn_failed_recoverable(&mut self.to_client, &self.state, code).await
                } else {
                    send_turn_failed(&mut self.to_client, &self.state, code).await;
                    false
                }
            }
        }
    }
}

/// 跑一場經獨立節點的語音會話，直到任一端結束。
pub(crate) async fn run(
    client: WebSocket,
    session: VoiceSession,
    claim: Option<(ServiceNode, SessionClaim)>,
    language: SessionLanguage,
    state: AppState,
) {
    let user = session.user_id();
    let conv_id = session.conversation_id();
    let conversation_lang = language.code().to_string();
    let iso_lang = iso_language(&conversation_lang);
    let turn_lang = language.for_turn().map(str::to_string);

    let mut claim = claim;
    let mut excluded = Vec::new();
    let (node, socket, _claim) = loop {
        let (node, claim_now) = match claim.take() {
            Some(pair) => pair,
            None => match state
                .voice_service_nodes
                .claim_session(&state.pool, &excluded)
                .await
            {
                Some(pair) => pair,
                None => {
                    tracing::warn!("no healthy voice node for a session");
                    return;
                }
            },
        };
        let token = node.token.as_ref();
        match connect(
            &node,
            iso_lang,
            token,
            state.voice_service_nodes.insecure_node_http(),
        )
        .await
        {
            Ok(socket) => break (node, socket, claim_now),
            Err(err) => {
                if err == ConnectError::Unreachable {
                    // 日誌只記節點識別，不含網址
                    tracing::warn!(node = %node.id, "cannot reach the voice node");
                }
                if matches!(err, ConnectError::Unreachable | ConnectError::Unauthorized) {
                    if err == ConnectError::Unauthorized {
                        // 只提示設定名稱，不記密鑰內容
                        tracing::warn!(node = %node.id, "voice node rejected the session token (check VOICE_NODE_TOKEN)");
                    }
                    state.voice_service_nodes.mark_session_unhealthy(&node);
                }
                excluded.push(node.id);
                if excluded.len() >= 2 {
                    return;
                }
            }
        }
    };

    let (to_node, mut from_node) = socket.split();
    let (mut to_client, mut from_client) = client.split();
    // 重連時對話最後一則可能還沒有回覆：下一句要併進去。
    // 要在 accepted 之前查：之後才從文字端送出的訊息不算。
    let last_reply_unheard = ends_with_unanswered_student(&state.pool, conv_id).await;
    if send_json(
        &mut to_client,
        json!({"type": "sglang.input_audio.accepted"}),
    )
    .await
    .is_err()
    {
        return;
    }
    let (internal_tx, mut internal_rx) = mpsc::unbounded_channel();
    let key = node.key();
    let mut relay = Relay {
        state: state.clone(),
        user,
        conv_id,
        conversation_lang,
        turn_lang,
        to_client,
        to_node,
        internal_tx,
        active: None,
        last_item_id: None,
        last_node_reply: None,
        next_node_reply: 1,
        last_reply_unheard,
        pending: Vec::new(),
    };

    let mut last_frame = Instant::now();
    let mut serving = tokio::time::interval(SERVING_CHECK);
    serving.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let keep_going = tokio::select! {
            () = tokio::time::sleep_until(last_frame + CLIENT_IDLE_TIMEOUT) => {
                tracing::info!("voice session closed: no frames from the browser");
                false
            }
            frame = from_client.next() => match frame {
                Some(Ok(ClientFrame::Text(text))) => {
                    last_frame = Instant::now();
                    relay.on_client(text.as_str()).await
                }
                Some(Ok(ClientFrame::Binary(_))) => {
                    last_frame = Instant::now();
                    true
                }
                Some(Ok(ClientFrame::Close(_))) | Some(Err(_)) | None => false,
                Some(Ok(_)) => true,
            },
            frame = from_node.next() => match frame {
                Some(Ok(NodeFrame::Text(text))) => relay.on_node_text(text.as_str()).await,
                Some(Ok(NodeFrame::Binary(bytes))) => relay.on_node_binary(&bytes).await,
                Some(Ok(NodeFrame::Close(_))) | Some(Err(_)) | None => {
                    tracing::info!("voice session closed: the voice node went away");
                    false
                }
                Some(Ok(_)) => true,
            },
            Some(event) = internal_rx.recv() => relay.on_internal(event).await,
            _ = serving.tick() => {
                // 節點被停用或刪除：結束這場，瀏覽器會當成中斷，學生重新按「即時」就會改選別的節點
                state.voice_service_nodes.is_serving(&state.pool, key).await
            }
        };
        if !keep_going {
            break;
        }
    }

    // 離開時還在等成為一輪的發言：畫面上已經有了，不存的話重整後就不見
    if !relay.pending.is_empty() {
        let text = std::mem::take(&mut relay.pending).join(" ");
        relay.save_unsent(&text).await;
    }
    relay.active = None;
    let _ = relay.node_send(json!({"type": "session.end"})).await;
    let _ = relay.to_node.close().await;
    let _ = relay.to_client.send(ClientFrame::Close(None)).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        voice::nodes::{NodeId, NodeStatus},
        voice::service_nodes::Kind,
    };
    use tokio::io::AsyncReadExt;

    #[test]
    fn heard_reports_follow_the_latest_reply_even_after_playback_ends() {
        let mut unheard = false;
        assert!(apply_heard(Some(1), 1, 0, &mut unheard));
        assert!(unheard);
        assert!(apply_heard(Some(1), 1, 8, &mut unheard));
        assert!(!unheard);
        assert!(!apply_heard(Some(2), 1, 0, &mut unheard));
        assert!(!unheard);
        assert!(!apply_heard(None, 1, 0, &mut unheard));
        assert!(!apply_heard(Some(2), 3, 0, &mut unheard));
        assert!(apply_heard(Some(2), 2, 0, &mut unheard));
        assert!(unheard);
    }

    #[test]
    fn the_node_events_that_count_toward_the_funnel_map_to_their_stages() {
        assert_eq!(
            funnel_stage_for("speech.started"),
            Some(funnel::SPEECH_DETECTED)
        );
        assert_eq!(
            funnel_stage_for("speech.stopped"),
            Some(funnel::ASR_REQUESTED)
        );
        assert_eq!(
            funnel_stage_for("utterance.too_short"),
            Some(funnel::TOO_SHORT)
        );
        // 辨識結果與丟棄有各自的條件，不由這張表記錄；其他事件不計入漏斗
        assert_eq!(funnel_stage_for("utterance.transcribed"), None);
        assert_eq!(funnel_stage_for("reply.done"), None);
    }

    #[tokio::test]
    async fn an_https_node_is_dialled_with_tls() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("https://{}", listener.local_addr().unwrap());
        let node = ServiceNode {
            id: NodeId::Env,
            kind: Kind::Session,
            name: "tls".into(),
            url,
            status: NodeStatus::Active,
            token: None,
        };
        let dial = connect(&node, "zh", None, false);
        tokio::pin!(dial);
        let (mut socket, _) = tokio::select! {
            biased;
            accepted = listener.accept() => accepted.unwrap(),
            _ = &mut dial => panic!("gave up without dialling the node"),
        };
        let first_byte = async move {
            let mut first = [0_u8; 1];
            let read = socket.read(&mut first).await.unwrap();
            (read == 1).then_some(first[0])
        };
        let (first, connected) = tokio::join!(first_byte, &mut dial);
        // 0x16 是 TLS handshake record：密鑰與語音不會以明文送出
        assert_eq!(first, Some(0x16));
        assert!(connected.is_err(), "the listener does not speak TLS");
    }
}
