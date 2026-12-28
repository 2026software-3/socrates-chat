use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use rustls::{ClientConfig, RootCertStore};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream,
    tungstenite::{
        self, Message as NodeFrame,
        client::IntoClientRequest,
        http::{HeaderValue, StatusCode, header},
    },
};

use crate::voice::{
    nodes::CONNECT_TIMEOUT,
    orchestrator::funnel,
    service_nodes::{NODE_PROTOCOL_VERSION, NodeToken, ServiceNode},
};

pub(crate) type NodeSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// 連上節點後等 `session.ready` 的時間。
const READY_TIMEOUT: Duration = Duration::from_secs(3);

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
pub(super) fn funnel_stage_for(event_type: &str) -> Option<&'static str> {
    match event_type {
        "speech.started" => Some(funnel::SPEECH_DETECTED),
        "speech.stopped" => Some(funnel::ASR_REQUESTED),
        "utterance.too_short" => Some(funnel::TOO_SHORT),
        _ => None,
    }
}

/// 連 `wss://` 節點用的 TLS 設定。相依樹同時啟用 rustls 的 ring 與 aws-lc-rs，沒有唯一的預設
/// provider（讓套件自己挑會 panic），所以明指 ring；信任的根憑證與健康探測（reqwest）一致。
fn tls_connector() -> Option<Connector> {
    static CONFIG: LazyLock<Option<Arc<ClientConfig>>> = LazyLock::new(|| {
        let roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .ok()?;
        Some(Arc::new(
            builder.with_root_certificates(roots).with_no_client_auth(),
        ))
    });
    CONFIG.clone().map(Connector::Rustls)
}

/// 連上節點並完成 `session.start`／`session.ready`。`token` 為 `Some` 時以 bearer 標頭送出。
pub(super) async fn connect(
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

#[cfg(test)]
mod tests {
    use tokio::io::AsyncReadExt;

    use crate::voice::{
        nodes::{NodeId, NodeStatus},
        service_nodes::Kind,
    };

    use super::*;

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
