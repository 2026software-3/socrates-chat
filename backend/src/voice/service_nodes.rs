//! 語音服務節點（S-19.1）：Rust 直接協調語音（`voice_orchestrator`）用的 ASR／TTS 節點池。
//!
//! 節點＝環境變數（`VOICE_ASR_URL`、`VOICE_TTS_URL`，各自固定存在的「環境節點」）加上管理頁登錄的節點
//! （表 `voice_service_nodes`）。ASR／TTS 是無狀態 HTTP 服務，所以不綁場次：**每次請求**挑一個
//! `active` 且健康、進行中請求最少的節點，失敗就換另一個重試一次。
//! 健康狀態與進行中的請求數都在記憶體，重啟後歸零。

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use futures_util::future::join_all;
use reqwest::Url;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    AppState,
    mutex::lock,
    observability::metrics::Metrics,
    teacher_keys::crypto::KeyCipher,
    voice::nodes::{
        FAILURES_TO_DEGRADE, LIST_TTL, NodeId, NodeStatus, PROBE_INTERVAL, PROBE_TIMEOUT,
    },
    voice::orchestrator::{
        HttpRealtimeAsr, HttpRealtimeTts, RealtimeAsr, RealtimeTts, VoiceBackendError,
    },
};

/// 環境節點的保留名稱（管理者不能取同名）。
pub const ENV_ASR: &str = "env-asr";
pub const ENV_TTS: &str = "env-tts";
pub const ENV_SESSION: &str = "env-session";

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

    fn env(kind: Kind, url: &str) -> Self {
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
    fn pick_key(&self, in_flight: usize) -> (usize, u8, &str) {
        (
            in_flight,
            u8::from(self.id != NodeId::Env),
            self.name.as_str(),
        )
    }
}

impl ServiceNode {
    /// 語音節點的 WebSocket 位址：`http(s)://host:port` 換成 `ws(s)://host:port/v1/session`。
    /// 不能用的網址（見 `session_url_is_safe`）回 `None`，不連線、也不送密鑰。
    pub fn session_ws_url(&self, insecure_http: bool) -> Option<Url> {
        let mut url = Url::parse(&self.url).ok()?;
        if !session_url_is_safe(&url, insecure_http) {
            return None;
        }
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).ok()?;
        url.set_path("/v1/session");
        url.set_query(None);
        url.set_fragment(None);
        url.set_username("").ok()?;
        url.set_password(None).ok()?;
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

/// 語音節點支援的協定版本（S-21；`/health` 的 `protocol` 要包含它）。
pub const NODE_PROTOCOL_VERSION: u64 = 1;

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
    url.set_path(match kind {
        Kind::Asr => "/openapi.json",
        Kind::Tts | Kind::Session => "/health",
    });
    url.set_query(None);
    url.set_fragment(None);
    // reqwest 會把網址裡的帳密當成 Basic auth 送出；探測不帶任何憑證
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    Some(url)
}

type Row = (
    Uuid,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<Vec<u8>>,
);

#[derive(Default)]
struct Cache {
    nodes: Vec<ServiceNode>,
    checked: Option<Instant>,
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

pub struct VoiceServiceNodes {
    env: Vec<ServiceNode>,
    /// 解開節點密鑰密文的金鑰（與教師 key 相同的 `TEACHER_KEY_ENCRYPTION_KEYS`）；沒有就讀不到管理頁設定的密鑰。
    token_cipher: Option<Arc<KeyCipher>>,
    /// `VOICE_NODE_ALLOW_INSECURE_HTTP`：明文 `http://` 的語音節點不限本機與 tailnet。
    insecure_node_http: bool,
    /// 讀資料庫時持有這把鎖：並行的呼叫會等到新資料，而不是拿到還沒載入的空清單。
    cache: tokio::sync::Mutex<Cache>,
    /// 管理 API 改了節點：下一次讀取一定重讀資料庫。
    stale: AtomicBool,
    failures: Mutex<HashMap<Key, u32>>,
    in_flight: Mutex<HashMap<Key, usize>>,
    /// 沒有指標（單元測試的預設值）時不計數。
    metrics: Option<Arc<Metrics>>,
}

impl Default for VoiceServiceNodes {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl VoiceServiceNodes {
    pub fn new(env_asr: Option<&str>, env_tts: Option<&str>) -> Self {
        Self {
            env: env_asr
                .map(|url| ServiceNode::env(Kind::Asr, url))
                .into_iter()
                .chain(env_tts.map(|url| ServiceNode::env(Kind::Tts, url)))
                .collect(),
            token_cipher: None,
            insecure_node_http: false,
            cache: tokio::sync::Mutex::default(),
            stale: AtomicBool::new(false),
            failures: Mutex::default(),
            in_flight: Mutex::default(),
            metrics: None,
        }
    }

    /// 部署者表示節點所在網路可信（`VOICE_NODE_ALLOW_INSECURE_HTTP=1`）：明文 `http://` 的
    /// 語音節點不限本機與 tailnet。
    #[must_use]
    pub fn with_insecure_node_http(mut self, allow: bool) -> Self {
        if allow {
            tracing::warn!(
                "VOICE_NODE_ALLOW_INSECURE_HTTP is on: voice node tokens and audio may be sent unencrypted"
            );
        }
        self.insecure_node_http = allow;
        self
    }

    pub(crate) fn insecure_node_http(&self) -> bool {
        self.insecure_node_http
    }

    /// 設定固定存在的語音節點環境節點（`VOICE_NODE_URL`）與它的密鑰（`VOICE_NODE_TOKEN`）。
    #[must_use]
    pub fn with_env_session(mut self, url: Option<&str>, token: Option<NodeToken>) -> Self {
        self.env.extend(url.map(|url| {
            if health_url(Kind::Session, url, self.insecure_node_http).is_none() {
                tracing::warn!(
                    "VOICE_NODE_URL must use https:// unless it is a loopback or tailnet address; the voice node is unusable"
                );
            }
            let mut node = ServiceNode::env(Kind::Session, url);
            node.token = token.clone();
            node
        }));
        self
    }

    /// 設定解開節點密鑰密文的金鑰（`TEACHER_KEY_ENCRYPTION_KEYS`）。
    #[must_use]
    pub fn with_token_cipher(mut self, cipher: Option<Arc<KeyCipher>>) -> Self {
        self.token_cipher = cipher;
        self
    }

    /// 管理頁保存的密文 → 節點密鑰。讀不到（沒有金鑰、或金鑰已換）時記下節點編號，節點照常連線（會因缺密鑰被拒，計入不健康）。
    fn open_token(
        &self,
        id: Uuid,
        key_id: Option<String>,
        ciphertext: Option<Vec<u8>>,
    ) -> Option<NodeToken> {
        let (key_id, ciphertext) = (key_id?, ciphertext?);
        let opened = self
            .token_cipher
            .as_ref()
            .map(|cipher| cipher.decrypt(&key_id, &ciphertext));
        match opened {
            Some(Ok(token)) => Some(NodeToken::new(token)),
            _ => {
                tracing::warn!(node = %id, "voice node token cannot be opened");
                None
            }
        }
    }

    /// 同 [`Self::new`]，並把每次節點請求的結果記進指標（`socrates_voice_service_requests_total`）。
    pub fn with_metrics(
        env_asr: Option<&str>,
        env_tts: Option<&str>,
        metrics: Arc<Metrics>,
    ) -> Self {
        Self {
            metrics: Some(metrics),
            ..Self::new(env_asr, env_tts)
        }
    }

    fn record_request(&self, kind: Kind, outcome: &str) {
        if let Some(metrics) = &self.metrics {
            metrics.record_voice_service_request(kind.as_str(), outcome);
        }
    }

    /// 登錄表的節點（含 `draining`、`disabled`），2 秒 TTL；資料庫讀不到時沿用上一次的值。
    async fn registered(&self, pool: &PgPool) -> Vec<ServiceNode> {
        let mut cache = self.cache.lock().await;
        let invalidated = self.stale.swap(false, Ordering::SeqCst);
        if !invalidated && cache.checked.is_some_and(|at| at.elapsed() < LIST_TTL) {
            return cache.nodes.clone();
        }
        let read = tokio::time::timeout(
            Duration::from_secs(1),
            sqlx::query_as::<_, Row>(
                "SELECT id, name, kind, url, status, token_key_id, token_ciphertext
                 FROM voice_service_nodes ORDER BY name",
            )
            .fetch_all(pool),
        )
        .await;
        match read {
            Ok(Ok(rows)) => {
                cache.nodes = rows
                    .into_iter()
                    .filter_map(|(id, name, kind, url, status, key_id, ciphertext)| {
                        Some(ServiceNode {
                            id: NodeId::Db(id),
                            kind: Kind::parse(&kind)?,
                            name,
                            url,
                            status: NodeStatus::parse(&status)?,
                            token: self.open_token(id, key_id, ciphertext),
                        })
                    })
                    .collect();
            }
            Ok(Err(e)) => {
                tracing::warn!(class = %crate::error::db_error_class(&e), "failed to read voice service nodes");
            }
            Err(_) => tracing::warn!("timed out reading voice service nodes"),
        }
        cache.checked = Some(Instant::now());
        cache.nodes.clone()
    }

    /// 管理 API 改了節點後讓快取失效，這個程序下一次就看到新的清單。
    pub fn invalidate(&self) {
        self.stale.store(true, Ordering::SeqCst);
    }

    /// 環境節點加登錄表的所有節點（含非 `active`）。
    pub async fn all(&self, pool: &PgPool) -> Vec<ServiceNode> {
        let mut nodes = self.env.clone();
        nodes.extend(self.registered(pool).await);
        nodes
    }

    pub fn is_healthy(&self, key: Key) -> bool {
        lock(&self.failures)
            .get(&key)
            .is_none_or(|n| *n < FAILURES_TO_DEGRADE)
    }

    pub fn in_flight(&self, key: Key) -> usize {
        lock(&self.in_flight).get(&key).copied().unwrap_or(0)
    }

    /// 網址改了或節點刪了：舊的探測結果不再適用。
    pub fn forget(&self, key: Key) {
        lock(&self.failures).remove(&key);
    }

    pub fn record_probe(&self, key: Key, ok: bool) {
        let mut failures = lock(&self.failures);
        if ok {
            failures.remove(&key);
        } else {
            let n = failures.entry(key).or_insert(0);
            *n = (*n + 1).min(FAILURES_TO_DEGRADE);
        }
    }

    /// 可以接新請求的節點：`active` 且健康，排除指定者。
    pub async fn candidates(
        &self,
        pool: &PgPool,
        kind: Kind,
        exclude: &[NodeId],
    ) -> Vec<ServiceNode> {
        self.all(pool)
            .await
            .into_iter()
            .filter(|n| {
                n.kind == kind
                    && n.status == NodeStatus::Active
                    && !exclude.contains(&n.id)
                    && self.is_healthy(n.key())
            })
            .collect()
    }

    /// ASR 與 TTS 各至少有一個 `active` 且健康的節點（對話詳情的 `voice_realtime`）。
    pub async fn available(&self, pool: &PgPool) -> bool {
        let (asr, tts) = tokio::join!(
            self.candidates(pool, Kind::Asr, &[]),
            self.candidates(pool, Kind::Tts, &[])
        );
        !asr.is_empty() && !tts.is_empty()
    }

    /// 節點還在服務（未被停用或刪除）；場次每隔一段時間檢查，節點被停用後就結束。
    pub async fn is_serving(&self, pool: &PgPool, key: Key) -> bool {
        self.all(pool)
            .await
            .iter()
            .any(|n| n.key() == key && n.status != NodeStatus::Disabled)
    }

    /// 至少有一個 `active` 且健康的語音節點（S-21）。
    pub async fn session_available(&self, pool: &PgPool) -> bool {
        !self.candidates(pool, Kind::Session, &[]).await.is_empty()
    }

    /// 為一場語音挑一個語音節點，場次存活期間算一個進行中請求（放掉 [`SessionClaim`] 就扣回）。
    pub async fn claim_session(
        self: &Arc<Self>,
        pool: &PgPool,
        exclude: &[NodeId],
    ) -> Option<(ServiceNode, SessionClaim)> {
        let (node, in_flight) = self.claim(pool, Kind::Session, exclude).await?;
        Some((node, SessionClaim(in_flight)))
    }

    /// 連不上語音節點：立即標為不健康，不必等 3 次探測。
    pub fn mark_session_unhealthy(&self, node: &ServiceNode) {
        let mut failures = lock(&self.failures);
        failures.insert(node.key(), FAILURES_TO_DEGRADE);
    }

    /// 選節點並把進行中請求數加一（同一把鎖內完成，併發時不會都選到同一個）。
    async fn claim(
        self: &Arc<Self>,
        pool: &PgPool,
        kind: Kind,
        exclude: &[NodeId],
    ) -> Option<(ServiceNode, InFlight)> {
        let candidates = self.candidates(pool, kind, exclude).await;
        let mut counts = lock(&self.in_flight);
        let node = candidates.into_iter().min_by(|a, b| {
            let ka = a.pick_key(counts.get(&a.key()).copied().unwrap_or(0));
            let kb = b.pick_key(counts.get(&b.key()).copied().unwrap_or(0));
            ka.cmp(&kb)
        })?;
        *counts.entry(node.key()).or_insert(0) += 1;
        let guard = InFlight {
            nodes: Arc::clone(self),
            key: node.key(),
        };
        Some((node, guard))
    }

    pub async fn probe_all(&self, state: &AppState) {
        let nodes: Vec<_> = self
            .all(&state.pool)
            .await
            .into_iter()
            .filter(|n| n.status != NodeStatus::Disabled)
            .collect();
        if nodes.is_empty() {
            return;
        }
        let insecure_http = self.insecure_node_http;
        crate::observability::telemetry::in_component_span("background_job", "voice_service_nodes_probe", async {
            let job_metric = state
                .metrics
                .track_background_job("voice_service_nodes_probe");
            let results = join_all(nodes.into_iter().map(|node| async move {
                let target = format!("{}:{}", node.kind.as_str(), node.id);
                let ok = crate::observability::telemetry::in_component_span_with_target(
                    "voice_service_node_probe",
                    "health_check",
                    Some(&target),
                    probe(node.kind, &node.url, insecure_http),
                )
                .await;
                if !ok {
                    tracing::warn!(node = %node.id, kind = node.kind.as_str(), "voice service node health probe failed");
                }
                self.record_probe(node.key(), ok);
                ok
            }))
            .await;
            let all_ok = results.into_iter().all(std::convert::identity);
            job_metric.finish(if all_ok { "ok" } else { "degraded" });
        })
        .await;
    }
}

/// 進行中請求的計數；離開作用域（含 future 被取消）就減一。
struct InFlight {
    nodes: Arc<VoiceServiceNodes>,
    key: Key,
}

/// 一場語音佔用一個語音節點的名額；放掉時歸還。
pub struct SessionClaim(#[expect(dead_code, reason = "只靠 Drop 歸還名額")] InFlight);

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut counts = lock(&self.nodes.in_flight);
        if let Some(n) = counts.get_mut(&self.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                counts.remove(&self.key);
            }
        }
    }
}

static PROBE_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(PROBE_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
});

async fn probe(kind: Kind, url: &str, insecure_http: bool) -> bool {
    let Some(url) = health_url(kind, url, insecure_http) else {
        return false;
    };
    let mut req = PROBE_CLIENT.get(url);
    if let Some(tp) = crate::observability::telemetry::current_traceparent() {
        req = req.header(crate::observability::telemetry::TRACEPARENT_HEADER, tp);
    }
    let Ok(res) = req.send().await else {
        return false;
    };
    if !res.status().is_success() {
        return false;
    }
    match kind {
        Kind::Asr | Kind::Tts => true,
        // 語音節點要宣告相容的協定版本；版本不合視為不健康，而不是之後才靜默壞掉
        Kind::Session => res
            .json::<serde_json::Value>()
            .await
            .is_ok_and(|body| node_health_ok(&body)),
    }
}

pub fn spawn(state: &AppState) {
    let state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(PROBE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            state.voice_service_nodes.probe_all(&state).await;
        }
    });
}

/// 對池子裡的節點發請求：挑節點、呼叫；節點出錯就排除它、換另一個重試一次，請求本身被拒（4xx）則直接回錯。
/// 成功重置節點的連續失敗數；怎樣才計入失敗見下方（避免使用者輸入汙染共用的健康狀態）。
///
/// 兩次都失敗時回傳**最後一次的錯誤類別**（`ServerError` 或 `Unreachable`，沒有任何節點可用算 `Unreachable`），
/// 讓上層分得出「值得再試」（暫時性）與「再試也沒用」（`Failed`，請求本身被拒）。
async fn with_node<T, F, Fut>(
    nodes: &Arc<VoiceServiceNodes>,
    pool: &PgPool,
    kind: Kind,
    call: F,
) -> Result<T, VoiceBackendError>
where
    F: Fn(ServiceNode) -> Fut,
    Fut: Future<Output = Result<T, VoiceBackendError>>,
{
    let mut tried: Vec<NodeId> = Vec::new();
    let mut last = VoiceBackendError::Unreachable;
    for _ in 0..2 {
        let Some((node, _in_flight)) = nodes.claim(pool, kind, &tried).await else {
            // 第一次就沒有節點才算 no_node；重試時沒有別的節點可換只是沒得重試
            if tried.is_empty() {
                nodes.record_request(kind, "no_node");
            }
            break;
        };
        match call(node.clone()).await {
            Ok(value) => {
                nodes.record_request(kind, "ok");
                nodes.record_probe(node.key(), true);
                return Ok(value);
            }
            // 請求本身有問題（4xx）：換節點也一樣，不重試，也不怪節點
            Err(VoiceBackendError::Failed) => {
                nodes.record_request(kind, "client_error");
                return Err(VoiceBackendError::Failed);
            }
            Err(err) => {
                nodes.record_request(
                    kind,
                    if err == VoiceBackendError::Unreachable {
                        "unreachable"
                    } else {
                        "server_error"
                    },
                );
                // 只有「連不上」計入節點的連續失敗：5xx 與逾時可能是學生的輸入造成，
                // 若計入，一個人送壞請求就能把共用節點推到不健康。節點是否壞了由背景探測判斷。
                if err == VoiceBackendError::Unreachable {
                    nodes.record_probe(node.key(), false);
                }
                tracing::warn!(node = %node.id, kind = kind.as_str(), "voice service node request failed");
                last = err;
                tried.push(node.id);
            }
        }
    }
    Err(last)
}

pub struct PooledAsr {
    nodes: Arc<VoiceServiceNodes>,
    pool: PgPool,
    model: String,
    clients: Mutex<HashMap<String, Arc<HttpRealtimeAsr>>>,
}

impl PooledAsr {
    pub fn new(nodes: Arc<VoiceServiceNodes>, pool: PgPool, model: String) -> Self {
        Self {
            nodes,
            pool,
            model,
            clients: Mutex::default(),
        }
    }

    fn client(&self, url: &str) -> Arc<HttpRealtimeAsr> {
        lock(&self.clients)
            .entry(url.to_string())
            .or_insert_with(|| Arc::new(HttpRealtimeAsr::new(url, self.model.clone())))
            .clone()
    }
}

#[async_trait]
impl RealtimeAsr for PooledAsr {
    async fn transcribe(
        &self,
        wav_16k: Vec<u8>,
        iso_lang: &str,
    ) -> Result<String, VoiceBackendError> {
        with_node(&self.nodes, &self.pool, Kind::Asr, |node| {
            let client = self.client(&node.url);
            let wav = wav_16k.clone();
            async move { client.transcribe(wav, iso_lang).await }
        })
        .await
    }
}

pub struct PooledTts {
    nodes: Arc<VoiceServiceNodes>,
    pool: PgPool,
    model: String,
    voice: Option<String>,
    clients: Mutex<HashMap<String, Arc<HttpRealtimeTts>>>,
}

impl PooledTts {
    pub fn new(
        nodes: Arc<VoiceServiceNodes>,
        pool: PgPool,
        model: String,
        voice: Option<String>,
    ) -> Self {
        Self {
            nodes,
            pool,
            model,
            voice,
            clients: Mutex::default(),
        }
    }

    fn client(&self, url: &str) -> Arc<HttpRealtimeTts> {
        lock(&self.clients)
            .entry(url.to_string())
            .or_insert_with(|| {
                Arc::new(HttpRealtimeTts::new(
                    url,
                    self.model.clone(),
                    self.voice.clone(),
                ))
            })
            .clone()
    }
}

#[async_trait]
impl RealtimeTts for PooledTts {
    async fn synthesize_pcm(
        &self,
        text: &str,
        iso_lang: &str,
    ) -> Result<Vec<u8>, VoiceBackendError> {
        with_node(&self.nodes, &self.pool, Kind::Tts, |node| {
            let client = self.client(&node.url);
            async move { client.synthesize_pcm(text, iso_lang).await }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_health_url_depends_on_the_kind() {
        let url = |kind, base| health_url(kind, base, false).map(|u| u.to_string());
        assert_eq!(
            url(Kind::Tts, "http://10.0.0.5:8100/v1"),
            Some("http://10.0.0.5:8100/health".into())
        );
        assert_eq!(
            url(Kind::Asr, "https://asr.internal/v1?x=1#f"),
            Some("https://asr.internal/openapi.json".into())
        );
        assert_eq!(url(Kind::Tts, "ws://10.0.0.5/v1"), None);
        assert_eq!(url(Kind::Tts, "not a url"), None);
        let with_login = health_url(Kind::Tts, "http://user:pw@10.0.0.5:8100/v1", false).unwrap();
        assert_eq!(with_login.username(), "");
        assert_eq!(with_login.password(), None);
    }

    #[test]
    fn kinds_round_trip() {
        for kind in [Kind::Asr, Kind::Tts, Kind::Session] {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(Kind::parse("llm"), None);
    }

    #[test]
    fn the_env_session_node_carries_its_token_and_others_do_not() {
        let nodes = VoiceServiceNodes::new(None, None).with_env_session(
            Some("http://127.0.0.1:8300"),
            Some(NodeToken::new("s3cret".into())),
        );
        let env = nodes
            .env
            .iter()
            .find(|node| node.kind == Kind::Session)
            .unwrap();
        let token = env
            .token
            .as_ref()
            .expect("the env session node carries the token");
        assert_eq!(token.authorization(), "Bearer s3cret");
        // Debug 不顯示密鑰內容（節點本身的 Debug 也不會洩漏）
        assert!(!format!("{token:?}").contains("s3cret"));
        assert!(!format!("{env:?}").contains("s3cret"));
        // 管理頁登錄的節點沒有環境的密鑰
        assert!(node_at("http://10.0.0.5:8300").token.is_none());
    }

    fn node_at(url: &str) -> ServiceNode {
        ServiceNode {
            id: NodeId::Db(Uuid::new_v4()),
            kind: Kind::Session,
            name: "laptop".into(),
            url: url.into(),
            status: NodeStatus::Active,
            token: None,
        }
    }

    #[test]
    fn the_session_socket_follows_the_base_url_scheme() {
        let ws = |url| node_at(url).session_ws_url(false).map(|u| u.to_string());
        assert_eq!(
            ws("http://100.64.0.5:8300"),
            Some("ws://100.64.0.5:8300/v1/session".into())
        );
        assert_eq!(
            ws("https://voice.internal/base/?x=1#f"),
            Some("wss://voice.internal/v1/session".into())
        );
        assert_eq!(ws("ws://100.64.0.5:8300"), None);
        assert_eq!(ws("not a url"), None);
    }

    #[test]
    fn plain_http_is_only_for_loopback_and_the_tailnet() {
        let usable = |url: &str| {
            let socket = node_at(url).session_ws_url(false).is_some();
            // 健康探測與連線用同一條規則
            assert_eq!(
                socket,
                health_url(Kind::Session, url, false).is_some(),
                "{url}"
            );
            socket
        };
        for url in [
            "http://127.0.0.1:8300",
            "http://[::1]:8300",
            "http://localhost:8300",
            "http://100.64.0.1:8300",
            "http://100.127.255.254:8300",
            "http://[fd7a:115c:a1e0::1]:8300",
            "http://laptop.tail1234.ts.net:8300",
            "https://10.0.0.5:8300",
            "https://voice.internal",
        ] {
            assert!(usable(url), "{url}");
        }
        for url in [
            "http://10.0.0.5:8300",
            "http://192.168.1.5:8300",
            "http://172.17.0.1:8300",
            "http://100.63.255.255:8300",
            "http://100.128.0.1:8300",
            "http://[fd00::1]:8300",
            "http://voice-node:8300",
            "http://voice.internal:8300",
            "http://host.docker.internal:8300",
        ] {
            assert!(!usable(url), "{url}");
        }
    }

    #[test]
    fn the_insecure_http_switch_opens_other_hosts_but_nothing_else() {
        let url = "http://voice-node:8300";
        assert_eq!(node_at(url).session_ws_url(false), None);
        assert_eq!(
            node_at(url).session_ws_url(true).map(|u| u.to_string()),
            Some("ws://voice-node:8300/v1/session".into())
        );
        assert!(health_url(Kind::Session, url, true).is_some());
        assert_eq!(node_at("ws://voice-node:8300").session_ws_url(true), None);
    }

    #[test]
    fn the_session_socket_drops_credentials() {
        let url = node_at("http://user:pw@100.64.0.5:8300/v1")
            .session_ws_url(false)
            .unwrap();
        assert_eq!(url.username(), "");
        assert_eq!(url.password(), None);
    }

    #[test]
    fn a_node_is_healthy_only_when_ready_and_speaking_our_protocol() {
        let body = |ready: bool, protocol: &str| {
            serde_json::from_str::<serde_json::Value>(&format!(
                r#"{{"ready":{ready},"protocol":{protocol}}}"#
            ))
            .unwrap()
        };
        assert!(node_health_ok(&body(true, "[1]")));
        assert!(node_health_ok(&body(true, "[2, 1]")));
        assert!(!node_health_ok(&body(true, "[2]")));
        assert!(!node_health_ok(&body(false, "[1]")));
        assert!(!node_health_ok(&serde_json::json!({"ready": true})));
    }

    #[test]
    fn env_nodes_exist_only_for_the_urls_that_are_set() {
        let none = VoiceServiceNodes::new(None, None);
        assert!(none.env.is_empty());
        let both = VoiceServiceNodes::new(Some("http://a/v1"), Some("http://b/v1"));
        let names: Vec<_> = both.env.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, [ENV_ASR, ENV_TTS]);
    }

    #[test]
    fn fewest_in_flight_wins_then_env_then_name() {
        let env = ServiceNode::env(Kind::Tts, "http://e/v1");
        let mk = |name: &str| ServiceNode {
            id: NodeId::Db(Uuid::new_v4()),
            kind: Kind::Tts,
            name: name.into(),
            url: format!("http://{name}/v1"),
            status: NodeStatus::Active,
            token: None,
        };
        let (a, b) = (mk("a"), mk("b"));
        assert!(env.pick_key(0) < a.pick_key(0));
        assert!(a.pick_key(0) < b.pick_key(0));
        assert!(b.pick_key(0) < env.pick_key(1));
    }
}
