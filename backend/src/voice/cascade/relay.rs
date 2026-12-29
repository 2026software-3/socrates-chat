use std::time::Duration;

use axum::extract::ws::{Message as ClientFrame, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message as CascadeFrame;
use uuid::Uuid;

use crate::{AppState, voice::nodes::CONNECT_TIMEOUT};

use super::{
    heard::{HeardTracker, event_kind, record_heard},
    sessions::{VoiceSession, voice_session_prompt},
};

/// 進行中的場次多久檢查一次所屬節點是否已被停用或刪除；加上節點清單的快取時間，
/// 最慢約 2.5 秒內結束。
const REVOKE_CHECK: Duration = Duration::from_millis(500);

/// 瀏覽器可以送給 cascade 的事件。`session.update` 能改掉會話代號，一律不放行。
pub fn allow_client_event(kind: &str) -> bool {
    matches!(
        kind,
        "input_audio_buffer.append" | "response.cancel" | "conversation.item.truncate"
    )
}

/// 可以回給瀏覽器的事件：`session.created`／`session.updated` 帶著會話代號。
pub fn allow_server_event(kind: &str) -> bool {
    !matches!(kind, "session.created" | "session.updated")
}

fn parse_event(text: &str) -> Option<serde_json::Value> {
    serde_json::from_str(text).ok()
}

/// 兩邊互相轉送到其中一邊斷線。內容一律不寫日誌。
pub(super) async fn relay(client: WebSocket, mut session: VoiceSession, state: AppState) {
    let Some(mut notices) = session.take_notices() else {
        return;
    };
    let mut heard = HeardTracker::default();
    let Some(cascade) = connect(&mut session, &state).await else {
        return;
    };
    let (mut to_cascade, mut from_cascade) = cascade.split();
    let (mut to_client, mut from_client) = client.split();
    let configure = json!({
        "type": "session.update",
        "event_id": Uuid::new_v4().simple().to_string(),
        "session": {
            "type": "realtime",
            "instructions": voice_session_prompt(session.token()),
            "audio": {"input": {"format": {"type": "audio/pcm", "rate": 16000}}},
        },
    });
    if to_cascade
        .send(CascadeFrame::text(configure.to_string()))
        .await
        .is_err()
    {
        return;
    }
    let mut revoke_check = tokio::time::interval(REVOKE_CHECK);
    loop {
        tokio::select! {
            // 節點被停用或刪除：結束這場，瀏覽器會當成中斷，學生重新按「即時」就改選別的節點
            _ = revoke_check.tick() => {
                if !state.voice_nodes.still_serving(&state, session.node()).await {
                    break;
                }
            }
            frame = from_client.next() => match frame {
                Some(Ok(ClientFrame::Text(text))) => {
                    let event = parse_event(&text);
                    if let Some(event) = &event {
                        heard.from_client(event);
                    }
                    let allowed = event
                        .as_ref()
                        .is_some_and(|e| event_kind(e).is_some_and(allow_client_event));
                    if allowed && to_cascade.send(CascadeFrame::text(text.as_str())).await.is_err() {
                        break;
                    }
                }
                Some(Ok(ClientFrame::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            frame = from_cascade.next() => match frame {
                Some(Ok(CascadeFrame::Text(text))) => {
                    let event = parse_event(&text);
                    if let Some(chars) = event.as_ref().and_then(|e| heard.from_cascade(e)) {
                        record_heard(&state, session.conversation_id(), chars).await;
                    }
                    let allowed = event
                        .as_ref()
                        .is_some_and(|e| event_kind(e).is_some_and(allow_server_event));
                    if allowed && to_client.send(ClientFrame::text(text.as_str())).await.is_err() {
                        break;
                    }
                }
                Some(Ok(CascadeFrame::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            Some(notice) = notices.recv() => {
                if to_client.send(ClientFrame::text(notice)).await.is_err() {
                    break;
                }
            }
        }
    }
    let _ = to_cascade.send(CascadeFrame::Close(None)).await;
    let _ = to_client.send(ClientFrame::Close(None)).await;
}

type CascadeSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// 連上場次綁定的節點（每次最多等 `CONNECT_TIMEOUT`）。失敗就立即把該節點標為不健康，換下一個候選
/// 重試一次；仍失敗才放棄。
async fn connect(session: &mut VoiceSession, state: &AppState) -> Option<CascadeSocket> {
    use tokio_tungstenite::tungstenite::{
        client::IntoClientRequest,
        http::{HeaderName, HeaderValue},
    };

    let mut failed = Vec::new();
    for attempt in 0..2 {
        let node = session.node();
        let url = session.url.clone();
        let connected =
            crate::observability::telemetry::in_component_span("voice_cascade", "connect", async {
                let Ok(mut req) = url.as_str().into_client_request() else {
                    return None;
                };
                if let Some(tp) = crate::observability::telemetry::current_traceparent()
                    && let Ok(val) = HeaderValue::from_str(&tp)
                {
                    req.headers_mut().insert(
                        HeaderName::from_static(
                            crate::observability::telemetry::TRACEPARENT_HEADER,
                        ),
                        val,
                    );
                }
                if let Ok(rid) = crate::error::REQUEST_ID.try_with(Clone::clone)
                    && let Ok(val) = HeaderValue::from_str(&rid)
                {
                    req.headers_mut().insert(
                        HeaderName::from_static(crate::observability::telemetry::REQUEST_ID_HEADER),
                        val,
                    );
                }
                match tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(req))
                    .await
                {
                    Ok(Ok((socket, _))) => Some(socket),
                    _ => None,
                }
            })
            .await;
        if let Some(socket) = connected {
            return Some(socket);
        }
        // 日誌只記節點識別，不含網址
        tracing::warn!(%node, "cannot reach the voice cascade");
        state.voice_nodes.mark_unhealthy(node);
        failed.push(node);
        if attempt == 0 {
            let candidates = state.voice_nodes.candidates(state, &failed).await;
            if !state.voice_sessions.rebind(session, &candidates) {
                break;
            }
        }
    }
    None
}
