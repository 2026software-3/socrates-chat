use std::time::Duration;

use axum::extract::ws::{Message as ClientFrame, WebSocket};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use serde_json::{Value, json};
use tokio::{sync::mpsc, task::JoinHandle, time::Instant};
use tokio_tungstenite::tungstenite::Message as NodeFrame;
use uuid::Uuid;

use crate::{
    AppState,
    chat::{
        Submitted,
        reply::{Abandoned, ReplyText},
    },
    voice::{
        cascade::{VoiceSession, record_heard},
        orchestrator::{
            AI_FAILED, AbortOnDrop, CLIENT_IDLE_TIMEOUT, SessionLanguage, TTS_FAILED, ended_reply,
            ends_with_unanswered_student, funnel, iso_language, new_id, send_json,
            send_turn_discarded, send_turn_failed, send_turn_failed_recoverable,
        },
        service_nodes::{ServiceNode, SessionClaim},
        turn::{begin_reply_stream, save_unsent, submit_voice_turn},
    },
};

use super::transport::{ConnectError, NodeSocket, connect, funnel_stage_for};

/// 這麼久檢查一次節點是否還在服務（停用或刪除後，進行中的場次最慢在這段時間內結束）。
const SERVING_CHECK: Duration = Duration::from_secs(2);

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

/// S-21 permits repeated playback updates even after reply.done. Once the next
/// reply starts, recording progress by conversation would modify the wrong turn.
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
        // 打斷一定先於 turn.ready 到達（節點依序送出），這裡若還有殘留就直接放掉
        self.active = None;
        let submitted = match submit_voice_turn(
            &self.state,
            self.user,
            self.conv_id,
            &text,
            self.last_reply_unheard,
            self.turn_lang.as_deref(),
        )
        .await
        {
            Ok(submitted) => submitted,
            Err(code) => {
                send_turn_failed(&mut self.to_client, &self.state, code).await;
                return false;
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
                    match begin_reply_stream(self.state.clone(), self.user, *conversation, first)
                        .await
                    {
                        Ok(pair) => pair,
                        Err(code) => {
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
        save_unsent(
            &relay.state,
            relay.user,
            relay.conv_id,
            &text,
            relay.turn_lang.as_deref(),
        )
        .await;
    }
    relay.active = None;
    let _ = relay.node_send(json!({"type": "session.end"})).await;
    let _ = relay.to_node.close().await;
    let _ = relay.to_client.send(ClientFrame::Close(None)).await;
}
