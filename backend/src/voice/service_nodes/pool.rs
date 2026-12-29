use std::{
    collections::HashMap,
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    AppState,
    ai::read_bounded_body,
    mutex::lock,
    observability::metrics::Metrics,
    teacher_keys::crypto::KeyCipher,
    voice::{
        node_health::{HealthTracker, probe_get, run_probe_job, spawn_probe_loop},
        nodes::{LIST_TTL, NodeId, NodeStatus},
        orchestrator::VoiceBackendError,
    },
};

use super::{Key, Kind, NodeToken, ServiceNode, health_url, node_health_ok};

/// 健康檢查回應的上限；內容只有狀態與協定版本。
const MAX_HEALTH_BYTES: usize = 64 * 1024;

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

pub struct VoiceServiceNodes {
    pub(super) env: Vec<ServiceNode>,
    /// 解開節點密鑰密文的金鑰（與教師 key 相同的 `TEACHER_KEY_ENCRYPTION_KEYS`）；沒有就讀不到管理頁設定的密鑰。
    token_cipher: Option<Arc<KeyCipher>>,
    /// `VOICE_NODE_ALLOW_INSECURE_HTTP`：明文 `http://` 的語音節點不限本機與 tailnet。
    insecure_node_http: bool,
    /// 讀資料庫時持有這把鎖：並行的呼叫會等到新資料，而不是拿到還沒載入的空清單。
    cache: tokio::sync::Mutex<Cache>,
    /// 管理 API 改了節點：下一次讀取一定重讀資料庫。
    stale: AtomicBool,
    health: HealthTracker<Key>,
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
            health: HealthTracker::default(),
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
        self.health.is_healthy(key)
    }

    pub fn in_flight(&self, key: Key) -> usize {
        lock(&self.in_flight).get(&key).copied().unwrap_or(0)
    }

    /// 網址改了或節點刪了：舊的探測結果不再適用。
    pub fn forget(&self, key: Key) {
        self.health.forget(key);
    }

    pub fn record_probe(&self, key: Key, ok: bool) {
        self.health.record_probe(key, ok);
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
        self.health.mark_unhealthy(node.key());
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
        let insecure_http = self.insecure_node_http;
        run_probe_job(state, "voice_service_nodes_probe", nodes, |node| async move {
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

async fn probe(kind: Kind, url: &str, insecure_http: bool) -> bool {
    let Some(url) = health_url(kind, url, insecure_http) else {
        return false;
    };
    let Some(res) = probe_get(url).await else {
        return false;
    };
    match kind {
        Kind::Asr | Kind::Tts => true,
        // 語音節點要宣告相容的協定版本；版本不合視為不健康，而不是之後才靜默壞掉
        Kind::Session => read_bounded_body(res, MAX_HEALTH_BYTES)
            .await
            .and_then(|body| serde_json::from_slice::<serde_json::Value>(&body).ok())
            .is_some_and(|body| node_health_ok(&body)),
    }
}

pub fn spawn(state: &AppState) {
    spawn_probe_loop(state, |state| async move {
        state.voice_service_nodes.probe_all(&state).await;
    });
}

/// 對池子裡的節點發請求：挑節點、呼叫；節點出錯就排除它、換另一個重試一次，請求本身被拒（4xx）則直接回錯。
/// 成功重置節點的連續失敗數；怎樣才計入失敗見下方（避免使用者輸入汙染共用的健康狀態）。
///
/// 兩次都失敗時回傳**最後一次的錯誤類別**（`ServerError` 或 `Unreachable`，沒有任何節點可用算 `Unreachable`），
/// 讓上層分得出「值得再試」（暫時性）與「再試也沒用」（`Failed`，請求本身被拒）。
pub(super) async fn with_node<T, F, Fut>(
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
