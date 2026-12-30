use futures_util::StreamExt;
use tokio::time::{Instant, timeout_at};

use crate::{
    AppState,
    ai::{
        AiChunk, AiError, AiProvider, AiRequest, ChatRole, ChatTurn, TurnMeta,
        continuation_instruction, continuation_instruction_structured,
        json_reply::{ReplySplitter, Subject},
        language_retry_instruction,
        newline_entities::{self, NewlineEntities},
    },
    observability::diagnostics::Failure,
};

use super::live::LiveReply;

#[derive(Clone, Copy)]
pub(super) struct Guard<'a> {
    pub language: &'a str,
    pub settings: crate::ai::lang_check::GuardSettings,
}

fn continuation_request(
    req: &AiRequest,
    sent: &str,
    language: &str,
    structured: bool,
) -> AiRequest {
    let mut next = req.clone();
    if sent.trim().is_empty() {
        if let Some(last) = next.messages.last_mut() {
            last.content.push_str("\n\n");
            last.content.push_str(language_retry_instruction(language));
        }
    } else {
        next.messages.push(ChatTurn {
            role: ChatRole::Assistant,
            content: sent.to_string(),
        });
        next.messages.push(ChatTurn {
            role: ChatRole::User,
            content: if structured {
                continuation_instruction_structured(language)
            } else {
                continuation_instruction(language)
            }
            .to_string(),
        });
    }
    next
}

fn emit(reply: &LiveReply, sent: &mut String, emitted: &mut bool, piece: &str) {
    if !piece.is_empty() {
        *emitted = true;
        sent.push_str(piece);
        reply.delta(piece);
    }
}

/// 帳本要求 `next_question` 與回覆裡的問句逐字相同，所以跟回覆做一樣的轉換。
fn decode_next_question(meta: &mut TurnMeta) {
    if let Some(serde_json::Value::String(question)) = meta
        .exploration
        .as_mut()
        .and_then(|e| e.pointer_mut("/next_question/text"))
    {
        *question = newline_entities::decode(question);
    }
}

/// 一次 AI 串流呼叫。失敗時回傳「是否已經送出內容給學生」（決定能不能自動重試）與失敗的階段：
/// `request`（還沒開始串流）、`first_chunk`（等第一段時）、`mid_stream`（收到片段之後）、
/// `empty_reply`（串流正常結束但沒有文字）。
/// `after_care`：上一則回覆在關心學生的安危，這時不再用固定的話打斷，讓模型自己接。
/// 啟用 `lang_guard` 時，語言檢驗攔下會從已送出的地方接續；接續共用同一個完整回覆期限，不會延長一則回覆的總時間。
#[expect(
    clippy::too_many_arguments,
    reason = "一次串流呼叫的各項選項，只有 `generate` 呼叫"
)]
pub(super) async fn attempt(
    ai: &dyn AiProvider,
    state: &AppState,
    reply: &LiveReply,
    req: &AiRequest,
    lang_guard: Option<Guard<'_>>,
    scrub: bool,
    schema: Option<crate::ai::ReplySchema>,
    after_care: bool,
) -> Result<(String, TurnMeta), (AiError, bool, Stage)> {
    let structured = schema.is_some();
    let start = Instant::now();
    let total_deadline = start + state.config.ai_total_timeout;
    let mut monitor =
        lang_guard.map(|g| crate::ai::lang_check::Monitor::new(g.language, g.settings));
    let mut request = req.clone();
    let mut sent = String::new();
    let mut emitted = false;
    let mut continuations = 0u32;
    loop {
        // 建立連線與等待第一個片段共用同一個首 token 期限（S-03.5）
        let first_token_deadline =
            (Instant::now() + state.config.ai_first_token_timeout).min(total_deadline);
        let opened = timeout_at(first_token_deadline, async {
            if let Some(schema) = &schema {
                ai.stream_chat_structured(request.clone(), schema.clone())
                    .await
            } else {
                ai.stream_chat(request.clone()).await
            }
        })
        .await;
        let mut stream = match opened {
            Ok(Ok(s)) => s,
            Ok(Err(error)) => return Err((error, emitted, Stage::Request)),
            Err(_) => return Err((deadline(), emitted, Stage::Request)),
        };
        let mut got_chunk = false;
        let mut got_text = false;
        let mut splitter = ReplySplitter::new(structured);
        // 模型寫成 HTML 代碼的換行；在送出與保存共用的這一處轉換，文字與語音都經過
        let mut newlines = NewlineEntities::default();
        // 維度規則的對話：拿掉給學生看的文字裡的內部代號與「（關鍵詞：…）」標註（只在這裡，存檔與串流一致）
        let mut filter = scrub.then(crate::chat::dimension_dialogue::ReplyFilter::default);
        let mut rejected = None;
        loop {
            let limit = if got_chunk {
                total_deadline
            } else {
                first_token_deadline
            };
            let failure = match timeout_at(limit, stream.next()).await {
                Err(_) => deadline(),
                Ok(Some(Err(error))) => error,
                Ok(None) => break,
                Ok(Some(Ok(AiChunk::ReasoningStarted))) => {
                    got_chunk = true;
                    continue;
                }
                Ok(Some(Ok(AiChunk::Text(chunk)))) => {
                    // 空片段（模型開始推理）也算首個 token，但沒有文字可送
                    got_chunk = true;
                    got_text |= !chunk.is_empty();
                    let mut out = splitter.push(&chunk);
                    // 判斷在回覆之前就到了：不必等回覆寫完，學生也不會看到
                    let subject = splitter.subject();
                    if sent.is_empty()
                        && !after_care
                        && matches!(subject, Subject::OffTopic | Subject::UnclearSafety)
                    {
                        let mut meta = crate::ai::parse_turn_meta(true, "{}", 0);
                        meta.subject = subject;
                        return Ok((String::new(), meta));
                    }
                    out = newlines.push(&out);
                    if let Some(filter) = filter.as_mut() {
                        out = filter.push(&out);
                    }
                    if out.is_empty() {
                        continue;
                    }
                    if let Some(monitor) = monitor.as_mut() {
                        let pushed = monitor.push(&out);
                        emit(reply, &mut sent, &mut emitted, &pushed.passed);
                        if pushed.rejected.is_some() {
                            rejected = pushed.rejected;
                            break;
                        }
                    } else {
                        emit(reply, &mut sent, &mut emitted, &out);
                    }
                    continue;
                }
            };
            // 回覆已完整送出，之後產生 META（例如探索 JSON）時逾時或斷線：學生已讀到整段回覆，
            // 照常保存，只讓 META 缺漏（解析失敗的處理同一般的壞 META）。staging 2026-12-10。
            if splitter.reply_complete() {
                tracing::warn!(
                    class = ?failure.class,
                    "AI reply was complete; its metadata failed, keeping the reply"
                );
                break;
            }
            return Err((failure, emitted, stream_stage(got_chunk)));
        }
        if rejected.is_none() {
            let delimited = splitter.has_meta();
            let subject = splitter.subject();
            let (mut rest, meta_raw) = splitter.finish();
            rest = newlines.push(&rest);
            rest.push_str(&newlines.finish());
            if let Some(mut filter) = filter {
                rest = filter.push(&rest);
                rest.push_str(&filter.finish());
            }
            let tail = if let Some(monitor) = monitor.as_mut() {
                let pushed = monitor.push(&rest);
                emit(reply, &mut sent, &mut emitted, &pushed.passed);
                match pushed.rejected {
                    Some(r) => Err(r),
                    None => {
                        let last = monitor.finish();
                        last.rejected.map_or(Ok(last.passed), Err)
                    }
                }
            } else {
                emit(reply, &mut sent, &mut emitted, &rest);
                Ok(String::new())
            };
            match tail {
                Ok(tail) => {
                    emit(reply, &mut sent, &mut emitted, &tail);
                    if let (Some(guard), Some(monitor)) = (lang_guard, monitor.as_ref())
                        && monitor.gave_up()
                    {
                        tracing::warn!(
                            language = guard.language,
                            continuations,
                            "AI reply kept switching language; passed through after the retry limit"
                        );
                    }
                    if sent.trim().is_empty() {
                        // 結構化模式下收到了文字卻解不出回覆：供應商沒照 schema 回，不是模型沒產出
                        let error = if structured && got_text {
                            AiError::schema_ignored()
                        } else {
                            AiError::invalid_output()
                        };
                        return Err((error, emitted, Stage::EmptyReply));
                    }
                    let text = sent.trim().to_string();
                    let mut meta =
                        crate::ai::parse_turn_meta(delimited, &meta_raw, text.chars().count());
                    meta.subject = subject;
                    decode_next_question(&mut meta);
                    return Ok((text, meta));
                }
                Err(r) => rejected = Some(r),
            }
        }
        // 丟掉串流就會關閉上游連線，不再等它或花 token
        drop(stream);
        let (Some(r), Some(guard), Some(monitor)) = (rejected, lang_guard, monitor.as_mut()) else {
            unreachable!("only the language monitor rejects a reply");
        };
        continuations += 1;
        tracing::warn!(
            language = guard.language,
            foreign_share = r.share.ratio(),
            continuation = continuations,
            sent_chars = sent.chars().count(),
            "AI reply switched language; continuing from what was sent"
        );
        request = continuation_request(req, &sent, guard.language, structured);
        monitor.begin_continuation(&sent);
    }
}

/// 我們自己的期限到了（首 token 或總時間，S-03.5），不是供應商回報的逾時。
fn deadline() -> AiError {
    AiError::classified(Failure::Timeout).with_kind(crate::ai::ErrorKind::Deadline)
}

/// 一次 AI 呼叫失敗在哪個階段；用列舉（一個位元組），失敗結果才不會超過 clippy `result_large_err`。
#[derive(Clone, Copy)]
pub(super) enum Stage {
    Request,
    FirstChunk,
    MidStream,
    EmptyReply,
}

impl Stage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::FirstChunk => "first_chunk",
            Self::MidStream => "mid_stream",
            Self::EmptyReply => "empty_reply",
        }
    }
}

fn stream_stage(got_chunk: bool) -> Stage {
    if got_chunk {
        Stage::MidStream
    } else {
        Stage::FirstChunk
    }
}

/// 對話回覆的一次 AI 呼叫失敗：只記分類、HTTP 狀態、錯誤種類與代碼、階段與時間，
/// 不含 key、提示或對話原文；用來分辨供應商是一開始就回錯誤，還是串流中途出錯。
pub(super) fn log_attempt_failure(
    error: &AiError,
    model: &str,
    retry: i32,
    emitted: bool,
    stage: Stage,
    elapsed: std::time::Duration,
) {
    tracing::warn!(
        class = error.class.code(),
        model,
        retry,
        stage = stage.as_str(),
        emitted,
        http_status = error.http_status(),
        error_kind = error.kind(),
        provider_status = error.provider_status(),
        event_code = error.event_code(),
        elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        "chat reply attempt failed"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recorded_question_still_matches_the_decoded_reply() {
        let mut meta = crate::ai::parse_meta(
            r##"{"exploration":{"next_question":{"text":"小華呢？&#10;為什麼？&lt;"}}}"##,
        );
        decode_next_question(&mut meta);
        assert_eq!(
            meta.exploration.unwrap()["next_question"]["text"],
            "小華呢？\n為什麼？&lt;"
        );
        let mut without_question =
            crate::ai::parse_meta(r#"{"exploration":{"next_question":null}}"#);
        decode_next_question(&mut without_question);
        assert!(without_question.exploration.unwrap()["next_question"].is_null());
    }
}
