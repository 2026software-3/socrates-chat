//! 語音節點與語音服務節點共用的健康狀態追蹤、背景探測與 HTTP 用戶端快取。

use std::{
    collections::HashMap,
    future::Future,
    hash::Hash,
    sync::{Arc, LazyLock, Mutex},
};

use futures_util::future::join_all;
use reqwest::Url;

use crate::{
    AppState,
    mutex::lock,
    voice::{
        nodes::{FAILURES_TO_DEGRADE, NodeId, PROBE_INTERVAL, PROBE_TIMEOUT},
        with_traceparent,
    },
};

/// 連續失敗計數器：`FAILURES_TO_DEGRADE` 次以上標為不健康，一次成功即恢復。
pub(crate) struct HealthTracker<K>(Mutex<HashMap<K, u32>>);

impl<K> Default for HealthTracker<K> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + Hash> HealthTracker<K> {
    pub(crate) fn is_healthy(&self, key: K) -> bool {
        lock(&self.0)
            .get(&key)
            .is_none_or(|n| *n < FAILURES_TO_DEGRADE)
    }

    /// 連線失敗時立即標為不健康，不必等連續多次探測。
    pub(crate) fn mark_unhealthy(&self, key: K) {
        lock(&self.0).insert(key, FAILURES_TO_DEGRADE);
    }

    pub(crate) fn record_probe(&self, key: K, ok: bool) {
        let mut failures = lock(&self.0);
        if ok {
            failures.remove(&key);
        } else {
            let n = failures.entry(key).or_insert(0);
            *n = (*n + 1).min(FAILURES_TO_DEGRADE);
        }
    }

    /// 網址改了或節點刪了：舊的探測結果不再適用。
    pub(crate) fn forget(&self, key: K) {
        lock(&self.0).remove(&key);
    }
}

pub(crate) static PROBE_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(PROBE_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
});

/// 對健康端點發 GET（帶 traceparent、不跟隨重導向），成功狀態回傳回應。
pub(crate) async fn probe_get(url: Url) -> Option<reqwest::Response> {
    let res = with_traceparent(PROBE_CLIENT.get(url)).send().await.ok()?;
    res.status().is_success().then_some(res)
}

/// 執行一批背景健康探測並回報 `background_job` span 與指標。
pub(crate) async fn run_probe_job<T, F, Fut>(
    state: &AppState,
    job_name: &'static str,
    nodes: Vec<T>,
    probe_one: F,
) where
    F: Fn(T) -> Fut,
    Fut: Future<Output = bool>,
{
    if nodes.is_empty() {
        return;
    }
    crate::observability::telemetry::in_component_span("background_job", job_name, async {
        let job_metric = state.metrics.track_background_job(job_name);
        let results = join_all(nodes.into_iter().map(probe_one)).await;
        let all_ok = results.into_iter().all(std::convert::identity);
        job_metric.finish(if all_ok { "ok" } else { "degraded" });
    })
    .await;
}

/// 啟動固定間隔的背景探測迴圈。
pub(crate) fn spawn_probe_loop<F, Fut>(state: &AppState, tick: F)
where
    F: Fn(AppState) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(PROBE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            tick(state.clone()).await;
        }
    });
}

/// 清除查詢字串、片段與帳密（避免 reqwest 送出 Basic auth），並套用指定路徑。
pub(crate) fn strip_url_for_endpoint(url: &mut Url, path: &str) -> Option<()> {
    url.set_path(path);
    url.set_query(None);
    url.set_fragment(None);
    // reqwest 會把網址裡的帳密當成 Basic auth 送出；探測與連線不帶網址內憑證
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    Some(())
}

/// 選節點的排序鍵：負載最少者優先，相同時環境節點優先，其次依名稱。
pub(crate) fn pick_key(load: usize, id: NodeId, name: &str) -> (usize, u8, &str) {
    (load, u8::from(id != NodeId::Env), name)
}

/// 依 URL 快取共用 HTTP 用戶端（`PooledAsr`、`PooledTts` 共用）。
pub(crate) struct UrlClientCache<T>(Mutex<HashMap<String, Arc<T>>>);

impl<T> Default for UrlClientCache<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T> UrlClientCache<T> {
    pub(crate) fn get_or_insert(&self, url: &str, init: impl FnOnce() -> T) -> Arc<T> {
        lock(&self.0)
            .entry(url.to_string())
            .or_insert_with(|| Arc::new(init()))
            .clone()
    }
}
