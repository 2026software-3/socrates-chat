use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream,
    tungstenite::{
        self, Message as NodeFrame,
        client::IntoClientRequest,
        http::{HeaderValue, StatusCode, header},
        protocol::WebSocketConfig,
    },
};

use crate::voice::{
    nodes::CONNECT_TIMEOUT,
    orchestrator::funnel,
    service_nodes::{NODE_PROTOCOL_VERSION, NodeToken, ServiceNode},
};

#[doc(hidden)]
pub type NodeSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// 連上節點後等 `session.ready` 的時間。
const READY_TIMEOUT: Duration = Duration::from_secs(3);
/// 節點單則事件的上限；語音分塊與逐字稿事件都遠小於此值。
const MAX_NODE_EVENT_BYTES: usize = 4 * 1024 * 1024;

fn socket_limits() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_NODE_EVENT_BYTES))
        .max_frame_size(Some(MAX_NODE_EVENT_BYTES))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[doc(hidden)]
pub enum ConnectError {
    /// 連不上或握手失敗：計入這個節點的不健康
    Unreachable,
    /// 節點回 503（場次已滿）：換一個，不影響健康判斷
    AtCapacity,
    /// 節點回 401（密鑰不符）：計入不健康，日誌提示檢查 `VOICE_NODE_TOKEN`
    Unauthorized,
}

/// 節點事件與語音漏斗階段的對應（節點不計數，由本體依事件彙總）。
/// `utterance.transcribed` 與 `utterance.discarded` 另有條件（例如辨識結果為空），在各自的分支記錄。
pub(super) fn funnel_stage_for(event_type: &str) -> Option<&'static str> {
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
#[doc(hidden)]
pub async fn connect(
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
        tokio_tungstenite::connect_async_tls_with_config(
            request,
            Some(socket_limits()),
            true,
            tls_connector(),
        ),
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
