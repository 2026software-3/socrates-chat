//! 語音服務節點（S-19.1）：Rust 直接協調語音（`voice_orchestrator`）用的 ASR／TTS 節點池。
//!
//! 節點＝環境變數（`VOICE_ASR_URL`、`VOICE_TTS_URL`，各自固定存在的「環境節點」）加上管理頁登錄的節點
//! （表 `voice_service_nodes`）。ASR／TTS 是無狀態 HTTP 服務，所以不綁場次：**每次請求**挑一個
//! `active` 且健康、進行中請求最少的節點，失敗就換另一個重試一次。
//! 健康狀態與進行中的請求數都在記憶體，重啟後歸零。

mod clients;
mod pool;
#[cfg(test)]
mod tests;

use std::{net::IpAddr, sync::Arc};

use reqwest::Url;

use crate::voice::{
    node_health::{pick_key, strip_url_for_endpoint},
    nodes::{NodeId, NodeStatus},
};

pub use clients::{PooledAsr, PooledTts};
pub use pool::{SessionClaim, VoiceServiceNodes, spawn};

/// 環境節點的保留名稱（管理者不能取同名）。
pub const ENV_ASR: &str = "env-asr";
pub const ENV_TTS: &str = "env-tts";
pub const ENV_SESSION: &str = "env-session";

/// 語音節點支援的協定版本（S-21；`/health` 的 `protocol` 要包含它）。
pub const NODE_PROTOCOL_VERSION: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Asr,
    Tts,
    /// 獨立的語音節點（S-21，`socrates-voice` repo）：一場語音一條 WebSocket，節點自己管 VAD、ASR、TTS。
    Session,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asr => "asr",
            Self::Tts => "tts",
            Self::Session => "session",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "asr" => Some(Self::Asr),
            "tts" => Some(Self::Tts),
            "session" => Some(Self::Session),
            _ => None,
        }
    }
}

/// 同一個節點 id（例如環境節點的 `Env`）在 ASR 與 TTS 各有一個，所以健康與計數都以 (種類, id) 為鍵。
pub type Key = (Kind, NodeId);

#[derive(Clone, Debug)]
pub struct ServiceNode {
    pub id: NodeId,
    pub kind: Kind,
    pub name: String,
    pub url: String,
    pub status: NodeStatus,
    /// 節點的 bearer 密鑰（S-21）：環境節點來自 `VOICE_NODE_TOKEN`，管理頁登錄的節點來自加密保存的密文。沒有就是 `None`。
    pub token: Option<NodeToken>,
}

impl ServiceNode {
    pub fn key(&self) -> Key {
        (self.kind, self.id)
    }

    pub(super) fn env(kind: Kind, url: &str) -> Self {
        Self {
            id: NodeId::Env,
            kind,
            name: match kind {
                Kind::Asr => ENV_ASR,
                Kind::Tts => ENV_TTS,
                Kind::Session => ENV_SESSION,
            }
            .into(),
            url: url.to_string(),
            status: NodeStatus::Active,
            token: None,
        }
    }

    /// 排序：進行中請求最少者優先，相同時環境節點優先，其次依名稱。
    pub(super) fn pick_key(&self, in_flight: usize) -> (usize, u8, &str) {
        pick_key(in_flight, self.id, &self.name)
    }

    /// 語音節點的 WebSocket 位址：`http(s)://host:port` 換成 `ws(s)://host:port/v1/session`。
    /// 不能用的網址（見 `session_url_is_safe`）回 `None`，不連線、也不送密鑰。
    pub fn session_ws_url(&self, insecure_http: bool) -> Option<Url> {
        let mut url = Url::parse(&self.url).ok()?;
        if !session_url_is_safe(&url, insecure_http) {
            return None;
        }
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).ok()?;
        strip_url_for_endpoint(&mut url, "/v1/session")?;
        Some(url)
    }
}

/// 語音節點（session）的網址能不能用。`https` 一律可以；`http` 是明文，密鑰與語音只限不出本機
/// （loopback），或走 tailnet（傳輸已由 WireGuard 加密）的位址，除非部署者開了
/// `VOICE_NODE_ALLOW_INSECURE_HTTP`。只判斷寫法，不做 DNS 解析。
pub(crate) fn session_url_is_safe(url: &Url, insecure_http: bool) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    match url.scheme() {
        "https" => true,
        // 部署者明示網路可信
        "http" if insecure_http => true,
        "http" => match host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
        {
            // 100.64.0.0/10：tailnet 使用的位址
            Ok(IpAddr::V4(ip)) => {
                let [a, b, ..] = ip.octets();
                ip.is_loopback() || (a == 100 && (64..=127).contains(&b))
            }
            // fd7a:115c:a1e0::/48：tailnet 的 IPv6 位址
            Ok(IpAddr::V6(ip)) => {
                ip.is_loopback() || ip.segments().starts_with(&[0xfd7a, 0x115c, 0xa1e0])
            }
            // `.ts.net` 是 MagicDNS 名稱，解析結果是 tailnet 位址
            Err(_) => {
                let name = host.trim_end_matches('.');
                name == "localhost" || name.ends_with(".ts.net")
            }
        },
        _ => false,
    }
}

/// 語音節點的 `/health` 回應：版本不合或還沒就緒都不算健康。
pub fn node_health_ok(body: &serde_json::Value) -> bool {
    body["ready"].as_bool() == Some(true)
        && body["protocol"]
            .as_array()
            .is_some_and(|v| v.iter().any(|n| n.as_u64() == Some(NODE_PROTOCOL_VERSION)))
}

/// 由服務的 base URL 推得健康端點：TTS 與語音節點是 `/health`，ASR（Whisper 的 FastAPI）是 `/openapi.json`；
/// 與 compose 的 `MONITORED_SERVICES` 預設一致，所以環境節點與同網址的監控項目會被併成一筆。
pub fn health_url(kind: Kind, base_url: &str, insecure_http: bool) -> Option<Url> {
    let mut url = Url::parse(base_url).ok()?;
    // session 節點不能用的網址不探測，也就不會算健康
    let usable = match kind {
        Kind::Session => session_url_is_safe(&url, insecure_http),
        Kind::Asr | Kind::Tts => matches!(url.scheme(), "http" | "https"),
    };
    if !usable {
        return None;
    }
    let path = match kind {
        Kind::Asr => "/openapi.json",
        Kind::Tts | Kind::Session => "/health",
    };
    strip_url_for_endpoint(&mut url, path)?;
    Some(url)
}

/// 語音節點的 bearer 密鑰（`VOICE_NODE_TOKEN`，S-21）。只送給環境的語音節點；`Debug` 不顯示內容，避免進入日誌。
#[derive(Clone)]
pub struct NodeToken(Arc<str>);

impl NodeToken {
    pub fn new(token: String) -> Self {
        Self(Arc::from(token))
    }

    /// `Authorization` 標頭的值。
    pub fn authorization(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

impl std::fmt::Debug for NodeToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NodeToken(<redacted>)")
    }
}
