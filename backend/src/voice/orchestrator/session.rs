use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use axum::extract::ws::{Message as ClientFrame, WebSocket};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    AppState,
    chat::{
        Submitted,
        reply::{Abandoned, ReplyText},
    },
    voice::{
        cascade::{HeardTracker, VoiceSession, record_heard},
        sentence::SentenceSplitter,
        turn::{begin_reply_stream, save_unsent, submit_voice_turn},
        vad::{TurnDetector, TurnEvent, encode_wav_16k_mono},
    },
};

use super::{
    VoiceEngine,
    http::{VoiceBackendError, transcribe_with_retry},
    protocol::{
        AI_FAILED, ASR_FAILED, AbortOnDrop, SessionLanguage, TTS_FAILED, VAD_FAILED, ended_reply,
        ends_with_unanswered_student, funnel, iso_language, new_id, send_json, send_turn_discarded,
        send_turn_failed, send_turn_failed_recoverable,
    },
};

/// 24 kHz 16-bit mono PCM，每包約 200 ms（4800 樣本 = 9600 位元組）。
const AUDIO_CHUNK_BYTES: usize = 9600;
/// 連續幾次語音活動偵測出錯就放棄整個會話（單次出錯只重建偵測器、讓學生再說一次）。
const MAX_CONSECUTIVE_VAD_FAILURES: u32 = 3;

enum ReplyOut {
    TextDelta {
        response_id: String,
        delta: String,
    },
    AudioDelta {
        response_id: String,
        item_id: String,
        delta_b64: String,
    },
    Progress {
        text_end: usize,
        audio_ms: f64,
    },
    Done {
        response_id: String,
    },
    TurnFailed {
        response_id: String,
        code: &'static str,
    },
}

struct ActiveReply {
    response_id: String,
    item_id: String,
    started: Instant,
    had_output: Arc<AtomicBool>,
    has_audio: bool,
    abandoned: Option<Abandoned>,
    _guard: AbortOnDrop<()>,
}

struct SessionState<'a> {
    user: Uuid,
    conv_id: Uuid,
    conversation_lang: &'a str,
    turn_lang: Option<&'a str>,
    iso_lang: &'static str,
    engine: &'a Arc<VoiceEngine>,
    state: &'a AppState,
    to_client: SplitSink<WebSocket, ClientFrame>,
    detector: TurnDetector,
    vad_failures: u32,
    heard_tracker: HeardTracker,
    active_reply: Option<ActiveReply>,
    last_item_id: Option<String>,
    last_reply_unheard: bool,
    pending_utterances: Vec<String>,
    asr_in_flight: usize,
    asr_tx: mpsc::UnboundedSender<(u64, Result<String, VoiceBackendError>)>,
    next_asr_seq: u64,
    next_asr_release: u64,
    asr_ready: BTreeMap<u64, Result<String, VoiceBackendError>>,
    reply_tx: mpsc::UnboundedSender<ReplyOut>,
}

impl SessionState<'_> {
    async fn browser(&mut self, value: Value) -> bool {
        send_json(&mut self.to_client, value).await.is_ok()
    }

    async fn on_client_text(&mut self, raw: &str) -> bool {
        let Ok(event) = serde_json::from_str::<Value>(raw) else {
            return true;
        };
        match event["type"].as_str() {
            Some("input_audio_buffer.append") => match event["audio"].as_str() {
                Some(b64) => self.on_audio_append(b64).await,
                None => true,
            },
            Some("response.cancel") => {
                self.cancel_active().await;
                true
            }
            Some("conversation.item.truncate") => {
                self.on_truncate(&event).await;
                true
            }
            // session.update 等其餘事件一律略過（S-05.5）。
            _ => true,
        }
    }

    async fn on_audio_append(&mut self, b64: &str) -> bool {
        let Ok(pcm_bytes) = STANDARD.decode(b64) else {
            return true;
        };
        let Ok(vad_events) = self.detector.feed_pcm16_le(&pcm_bytes).await else {
            self.vad_failures += 1;
            if self.vad_failures >= MAX_CONSECUTIVE_VAD_FAILURES {
                send_turn_failed(&mut self.to_client, self.state, VAD_FAILED).await;
                return false;
            }
            // 偵測器的內部狀態已不可信：換一個全新的，這一句請學生再說一次
            self.detector = self.engine.detector();
            return send_turn_failed_recoverable(&mut self.to_client, self.state, VAD_FAILED).await;
        };
        self.vad_failures = 0;
        for ev in vad_events {
            match ev {
                TurnEvent::SpeechStarted { .. } => {
                    self.state
                        .metrics
                        .record_voice_turn_stage(funnel::SPEECH_DETECTED);
                    if !self
                        .browser(json!({"type": "input_audio_buffer.speech_started"}))
                        .await
                    {
                        return false;
                    }
                    self.cancel_active().await;
                }
                TurnEvent::TurnStopped { valid, audio } => {
                    if valid {
                        if !self
                            .browser(json!({"type": "input_audio_buffer.speech_stopped"}))
                            .await
                        {
                            return false;
                        }
                        self.state
                            .metrics
                            .record_voice_turn_stage(funnel::ASR_REQUESTED);
                        let wav = encode_wav_16k_mono(&audio);
                        self.asr_in_flight += 1;
                        let asr = self.engine.asr.clone();
                        let tx = self.asr_tx.clone();
                        let lang_iso = self.iso_lang;
                        let seq = self.next_asr_seq;
                        self.next_asr_seq += 1;
                        tokio::spawn(crate::observability::diagnostics::inherit_request(
                            async move {
                                let result =
                                    transcribe_with_retry(asr.as_ref(), wav, lang_iso).await;
                                let _ = tx.send((seq, result));
                            },
                        ));
                    } else {
                        self.state
                            .metrics
                            .record_voice_turn_stage(funnel::TOO_SHORT);
                        if !self.flush_pending_turn().await {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    async fn on_truncate(&mut self, event: &Value) {
        let target = event["item_id"].as_str();
        let matches_active = self
            .active_reply
            .as_ref()
            .is_some_and(|r| target == Some(r.item_id.as_str()));
        let matches_last = self
            .last_item_id
            .as_deref()
            .is_some_and(|id| target == Some(id));
        if target.is_none() || matches_active || matches_last {
            self.heard_tracker.from_client(event);
            let chars = self.heard_tracker.estimated_heard();
            self.last_reply_unheard = chars == 0;
            record_heard(self.state, self.conv_id, chars).await;
        }
    }

    /// 依說話順序處理已完成的辨識結果；前面的句子還沒回來時，後面先回來的要等。
    async fn on_asr_ready(&mut self, seq: u64, res: Result<String, VoiceBackendError>) -> bool {
        self.asr_ready.insert(seq, res);
        while let Some(res) = self.asr_ready.remove(&self.next_asr_release) {
            self.next_asr_release += 1;
            if !self.handle_asr_result(res).await {
                return false;
            }
        }
        true
    }

    /// 處理一段辨識的結果（已依說話順序排好）。回傳 `false` 表示連線已斷、該結束會話。
    async fn handle_asr_result(&mut self, result: Result<String, VoiceBackendError>) -> bool {
        self.asr_in_flight = self.asr_in_flight.saturating_sub(1);
        let transcript = match result {
            Ok(transcript) => transcript,
            Err(_) => {
                // 已重試仍失敗：這一句丟掉，請學生再說一次，會話與其他句子不受影響
                if !send_turn_failed_recoverable(&mut self.to_client, self.state, ASR_FAILED).await
                {
                    return false;
                }
                return self.flush_pending_turn().await;
            }
        };
        let trimmed = transcript.trim().to_string();
        if trimmed.is_empty() {
            // 雜音或被幻聽過濾掉：明確告訴瀏覽器這一句沒有內容，否則畫面會一直停在「辨識中」
            if !send_turn_discarded(&mut self.to_client, self.state, "empty_transcript").await {
                return false;
            }
            return self.flush_pending_turn().await;
        }
        self.state
            .metrics
            .record_voice_turn_stage(funnel::TRANSCRIBED);
        let item_id = new_id();
        if !self
            .browser(json!({
                "type": "conversation.item.input_audio_transcription.completed",
                "item_id": item_id,
                "transcript": trimmed,
            }))
            .await
        {
            return false;
        }
        // 若瀏覽器已在等上一則未被取消的回覆，先打斷（對應前端對齊契約）。
        self.cancel_active().await;
        self.pending_utterances.push(trimmed);
        // patch_dialog 不變條件：使用者仍在說話（或有更晚的 ASR 進行中）時先累積，說完再開回覆。
        self.flush_pending_turn().await
    }

    async fn on_reply_out(&mut self, out: ReplyOut) -> bool {
        match out {
            ReplyOut::TextDelta { response_id, delta } => {
                if self
                    .active_reply
                    .as_ref()
                    .is_some_and(|r| r.response_id == response_id)
                {
                    let _ = self
                        .browser(json!({
                            "type": "response.output_text.delta",
                            "response_id": response_id,
                            "delta": delta,
                        }))
                        .await;
                }
                true
            }
            ReplyOut::AudioDelta {
                response_id,
                item_id,
                delta_b64,
            } => {
                if let Some(reply) = self
                    .active_reply
                    .as_mut()
                    .filter(|r| r.response_id == response_id)
                {
                    reply.has_audio = true;
                    let _ = self
                        .browser(json!({
                            "type": "response.output_audio.delta",
                            "response_id": response_id,
                            "item_id": item_id,
                            "delta": delta_b64,
                        }))
                        .await;
                }
                true
            }
            ReplyOut::Progress { text_end, audio_ms } => {
                self.heard_tracker.record_progress(text_end, audio_ms);
                true
            }
            ReplyOut::Done { response_id } => {
                if self
                    .active_reply
                    .as_ref()
                    .is_some_and(|r| r.response_id == response_id)
                {
                    self.active_reply = None;
                    self.last_reply_unheard = false;
                    let _ = self
                        .browser(json!({
                            "type": "response.done",
                            "response": {"id": response_id, "status": "completed"},
                        }))
                        .await;
                }
                true
            }
            ReplyOut::TurnFailed { response_id, code } => {
                // 已被取消或換成新回覆的舊回覆晚到的失敗，與現在這一輪無關
                if !self
                    .active_reply
                    .as_ref()
                    .is_some_and(|r| r.response_id == response_id)
                {
                    return true;
                }
                // AI 或語音合成這一輪失敗：學生訊息已保存，會話還能用，請他再說一次（或按重試）。
                // 其餘原因（教室 AI 不可用等）再說一次也不會好，仍結束會話。
                let recoverable = matches!(code, AI_FAILED | TTS_FAILED);
                if let Some(reply) = self.active_reply.take() {
                    // 沒說完的回覆照取消處理：記下聽到多少、退回沒用到的額度，下一句併進同一回合
                    self.settle_unfinished_reply(reply).await;
                }
                if recoverable {
                    send_turn_failed_recoverable(&mut self.to_client, self.state, code).await
                        && self.flush_pending_turn().await
                } else {
                    send_turn_failed(&mut self.to_client, self.state, code).await;
                    false
                }
            }
        }
    }

    async fn cancel_active(&mut self) {
        let Some(reply) = self.active_reply.take() else {
            return;
        };
        let response_id = reply.response_id.clone();
        self.settle_unfinished_reply(reply).await;
        let _ = self
            .browser(json!({
                "type": "response.done",
                "response": {"id": response_id, "status": "cancelled"},
            }))
            .await;
    }

    /// 沒說完的回覆（被打斷或失敗）的收尾：停掉產生與合成、退回沒用到的額度、記下學生聽到多少，
    /// 並標記「上一則沒被聽到」，讓學生接著說的話併進同一回合。
    async fn settle_unfinished_reply(&mut self, reply: ActiveReply) {
        let had_output = reply.had_output.load(Ordering::Acquire);
        let started = reply.started;
        let has_audio = reply.has_audio;
        let abandoned = reply.abandoned;
        drop(reply._guard);

        if !had_output {
            if let Some(abandoned) = abandoned {
                abandoned.notify_one();
            }
            tracing::info!(
                sent_any = false,
                elapsed_ms = started.elapsed().as_millis() as u64,
                "voice reply stream dropped before it finished"
            );
            self.last_reply_unheard = true;
            record_heard(self.state, self.conv_id, 0).await;
        } else if !has_audio {
            self.last_reply_unheard = true;
            record_heard(self.state, self.conv_id, 0).await;
        } else {
            let chars = self.heard_tracker.estimated_heard();
            self.last_reply_unheard = chars == 0;
            record_heard(self.state, self.conv_id, chars).await;
        }
    }

    async fn flush_pending_turn(&mut self) -> bool {
        if self.pending_utterances.is_empty()
            || self.asr_in_flight != 0
            || self.detector.is_speaking()
            || self.active_reply.is_some()
        {
            return true;
        }
        let combined = std::mem::take(&mut self.pending_utterances).join(" ");
        if !self.try_open_turn(&combined).await {
            return false;
        }
        self.last_reply_unheard = false;
        true
    }

    async fn try_open_turn(&mut self, utterance: &str) -> bool {
        let submitted = match submit_voice_turn(
            self.state,
            self.user,
            self.conv_id,
            utterance,
            self.last_reply_unheard,
            self.turn_lang,
        )
        .await
        {
            Ok(submitted) => submitted,
            Err(code) => {
                send_turn_failed(&mut self.to_client, self.state, code).await;
                return false;
            }
        };

        // 學生訊息已保存、產生權利已取得：這句話確實傳到 LLM 這一關了
        self.state
            .metrics
            .record_voice_turn_stage(funnel::DELIVERED);
        let response_id = new_id();
        let item_id = new_id();
        self.last_item_id = Some(item_id.clone());
        self.heard_tracker.reset_turn();

        match submitted {
            Submitted::Ended(_) => self.spawn_ended_reply(response_id, item_id).await,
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
                            send_turn_failed(&mut self.to_client, self.state, code).await;
                            return false;
                        }
                    };
                self.spawn_streaming_reply(response_id, item_id, text_rx, abandoned)
                    .await
            }
        }
    }

    async fn spawn_ended_reply(&mut self, response_id: String, item_id: String) -> bool {
        if !self
            .browser(json!({"type": "response.created", "response": {"id": response_id}}))
            .await
        {
            return false;
        }
        let had_output = Arc::new(AtomicBool::new(true));
        let tx = self.reply_tx.clone();
        let tts = self.engine.tts.clone();
        let resp_id = response_id.clone();
        let it_id = item_id.clone();
        let iso_lang = self.iso_lang;
        let fixed = ended_reply(self.conversation_lang).to_string();
        let handle = tokio::spawn(crate::observability::diagnostics::inherit_request(
            async move {
                let _ = tx.send(ReplyOut::TextDelta {
                    response_id: resp_id.clone(),
                    delta: fixed.clone(),
                });
                match tts.synthesize_pcm(&fixed, iso_lang).await {
                    Ok(pcm) => {
                        for chunk in pcm.chunks(AUDIO_CHUNK_BYTES) {
                            let _ = tx.send(ReplyOut::AudioDelta {
                                response_id: resp_id.clone(),
                                item_id: it_id.clone(),
                                delta_b64: STANDARD.encode(chunk),
                            });
                        }
                        let _ = tx.send(ReplyOut::Done {
                            response_id: resp_id,
                        });
                    }
                    Err(_) => {
                        let _ = tx.send(ReplyOut::TurnFailed {
                            response_id: resp_id,
                            code: TTS_FAILED,
                        });
                    }
                }
            },
        ));
        self.active_reply = Some(ActiveReply {
            response_id,
            item_id,
            started: Instant::now(),
            had_output,
            has_audio: false,
            abandoned: None,
            _guard: AbortOnDrop::new(handle),
        });
        true
    }

    async fn spawn_streaming_reply(
        &mut self,
        response_id: String,
        item_id: String,
        mut text_rx: mpsc::UnboundedReceiver<ReplyText>,
        abandoned: Abandoned,
    ) -> bool {
        if !self
            .browser(json!({"type": "response.created", "response": {"id": response_id}}))
            .await
        {
            abandoned.notify_one();
            return false;
        }

        let had_output = Arc::new(AtomicBool::new(false));
        let had_out_flag = had_output.clone();
        let tx = self.reply_tx.clone();
        let tts = self.engine.tts.clone();
        let resp_id = response_id.clone();
        let it_id = item_id.clone();
        let lang_owned = self.conversation_lang.to_string();
        let iso_lang = self.iso_lang;

        let handle = tokio::spawn(crate::observability::diagnostics::inherit_request(
            async move {
                let (sent_tx, mut sent_rx) = mpsc::unbounded_channel::<(String, usize)>();
                let tts_tx = tx.clone();
                let tts_resp_id = resp_id.clone();
                let tts_item_id = it_id.clone();
                let tts_handle = tokio::spawn(crate::observability::diagnostics::inherit_request(
                    async move {
                        let mut cumulative_ms = 0.0f64;
                        while let Some((sentence, text_end)) = sent_rx.recv().await {
                            let pcm = tts.synthesize_pcm(&sentence, iso_lang).await?;
                            for chunk in pcm.chunks(AUDIO_CHUNK_BYTES) {
                                let _ = tts_tx.send(ReplyOut::AudioDelta {
                                    response_id: tts_resp_id.clone(),
                                    item_id: tts_item_id.clone(),
                                    delta_b64: STANDARD.encode(chunk),
                                });
                            }
                            cumulative_ms += (pcm.len() as f64 / 48_000.0) * 1000.0;
                            let _ = tts_tx.send(ReplyOut::Progress {
                                text_end,
                                audio_ms: cumulative_ms,
                            });
                        }
                        Ok::<(), VoiceBackendError>(())
                    },
                ));
                let tts_abort = AbortOnDrop::new(tts_handle);

                let mut splitter = SentenceSplitter::new(&lang_owned);
                let mut failed = None;

                while let Some(item) = text_rx.recv().await {
                    match item {
                        ReplyText::Delta(delta) => {
                            had_out_flag.store(true, Ordering::Release);
                            let _ = tx.send(ReplyOut::TextDelta {
                                response_id: resp_id.clone(),
                                delta: delta.clone(),
                            });
                            for chunk in splitter.push(&delta) {
                                let _ = sent_tx.send((chunk.text, chunk.text_end_chars));
                            }
                        }
                        ReplyText::Failed(code) => {
                            failed = Some(code);
                            break;
                        }
                    }
                }

                if let Some(code) = failed {
                    let _ = tx.send(ReplyOut::TurnFailed {
                        response_id: resp_id,
                        code: code.unwrap_or(AI_FAILED),
                    });
                    return;
                }

                for chunk in splitter.finish() {
                    let _ = sent_tx.send((chunk.text, chunk.text_end_chars));
                }
                drop(sent_tx);

                if let Some(tts_join) = tts_abort.disarm() {
                    match tts_join.await {
                        Ok(Ok(())) => {
                            let _ = tx.send(ReplyOut::Done {
                                response_id: resp_id,
                            });
                        }
                        _ => {
                            let _ = tx.send(ReplyOut::TurnFailed {
                                response_id: resp_id,
                                code: TTS_FAILED,
                            });
                        }
                    }
                }
            },
        ));

        self.active_reply = Some(ActiveReply {
            response_id,
            item_id,
            started: Instant::now(),
            had_output,
            has_audio: false,
            abandoned: Some(abandoned),
            _guard: AbortOnDrop::new(handle),
        });
        true
    }
}

/// 一場伺服器直接協調的即時語音會話。
pub async fn run_session(
    client: WebSocket,
    session: VoiceSession,
    language: SessionLanguage,
    engine: Arc<VoiceEngine>,
    state: AppState,
) {
    let user = session.user_id();
    let conv_id = session.conversation_id();
    let conversation_lang = language.code();
    let iso_lang = iso_language(conversation_lang);
    let (mut to_client, mut from_client) = client.split();

    // 重連（或上一場在回覆失敗後結束）時，對話最後一則可能是還沒有回覆的學生訊息：
    // 下一句要併進去（回合數不變），不能疊在它後面（會被 `unanswered_message` 擋下）。
    // 要在 accepted 之前查：之後才從文字端送出的訊息不算。
    let last_reply_unheard = ends_with_unanswered_student(&state.pool, conv_id).await;

    // 讓前端 RealtimeSession 立刻解除 10 秒 watchdog 並進入聆聽狀態。
    if send_json(
        &mut to_client,
        json!({"type": "sglang.input_audio.accepted"}),
    )
    .await
    .is_err()
    {
        return;
    }

    // 每段音訊一個遞增序號：辨識是各自並行的，短句可能比前面的長句先回來，
    // 但學生說話的順序必須保留，所以結果依序號排好才處理。
    let (asr_tx, mut asr_rx) =
        mpsc::unbounded_channel::<(u64, Result<String, VoiceBackendError>)>();
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<ReplyOut>();

    let mut ctx = SessionState {
        user,
        conv_id,
        conversation_lang,
        turn_lang: language.for_turn(),
        iso_lang,
        engine: &engine,
        state: &state,
        to_client,
        detector: engine.detector(),
        vad_failures: 0,
        heard_tracker: HeardTracker::for_language(conversation_lang),
        active_reply: None,
        last_item_id: None,
        last_reply_unheard,
        pending_utterances: Vec::new(),
        asr_in_flight: 0,
        asr_tx,
        next_asr_seq: 0,
        next_asr_release: 0,
        asr_ready: BTreeMap::new(),
        reply_tx,
    };

    let mut last_client_frame = tokio::time::Instant::now();
    loop {
        let keep_going = tokio::select! {
            () = tokio::time::sleep_until(last_client_frame + engine.idle_timeout) => {
                tracing::info!("voice session closed: no frames from the browser");
                false
            }
            frame = from_client.next() => {
                if matches!(frame, Some(Ok(_))) {
                    last_client_frame = tokio::time::Instant::now();
                }
                match frame {
                    Some(Ok(ClientFrame::Text(raw))) => ctx.on_client_text(&raw).await,
                    Some(Ok(ClientFrame::Close(_))) | Some(Err(_)) | None => false,
                    Some(Ok(_)) => true,
                }
            }
            Some((seq, asr_res)) = asr_rx.recv() => ctx.on_asr_ready(seq, asr_res).await,
            Some(out) = reply_rx.recv() => ctx.on_reply_out(out).await,
        };
        if !keep_going {
            break;
        }
    }

    // 離開時還在等學生說完的發言：畫面上已經有了，不存的話重整後就不見
    if !ctx.pending_utterances.is_empty() {
        let text = std::mem::take(&mut ctx.pending_utterances).join(" ");
        save_unsent(ctx.state, ctx.user, ctx.conv_id, &text, ctx.turn_lang).await;
    }

    drop(ctx.active_reply);
    drop(session);
    let _ = ctx.to_client.send(ClientFrame::Close(None)).await;
}
