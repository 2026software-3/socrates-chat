//! 整體 API 的頻率與並發上限：擋單一來源或單一帳號的洪水，不取代登入鎖定與 AI 用量上限。
//!
//! 認得出帳號的請求算在帳號上，其餘（未登入、session 失效或偽造、這個程序第一次看到的 session）
//! 算在來源 IP 上。判斷只查記憶體，被擋下的請求不會碰資料庫。計數在記憶體，重啟後歸零。

use std::{
    collections::HashMap,
    hash::Hash,
    net::{IpAddr, SocketAddr},
    num::NonZeroU32,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    extract::{ConnectInfo, Request},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter, clock::Clock};
use tokio::sync::{Semaphore, SemaphorePermit};
use uuid::Uuid;

use crate::{
    AppState, auth,
    client_ip::{self, Cidr},
    error::ApiError,
    is_api_path,
    mutex::lock,
};

const RATE_LIMITED: ApiError = ApiError::new(
    StatusCode::TOO_MANY_REQUESTS,
    "rate_limited",
    "請求過於頻繁，請稍後再試",
);
const SERVER_BUSY: ApiError = ApiError::new(
    StatusCode::SERVICE_UNAVAILABLE,
    "server_busy",
    "系統忙碌中，請稍後再試",
);

const CLEANUP_EVERY: Duration = Duration::from_secs(60);
/// session 對照閒置這麼久就丟掉；下次請求再由資料庫認一次。
const SESSION_IDLE: Duration = Duration::from_secs(3600);

/// `API_RATE_*`、`API_MAX_CONCURRENT` 的設定值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiLimits {
    /// 每個來源 IP 的瞬間額度。校園 NAT 後整班共用一個 IP，不能小於整班同時開啟頁面的請求數。
    pub ip_burst: u32,
    /// 每個來源 IP 每秒回補幾個。
    pub ip_per_second: u32,
    pub user_burst: u32,
    pub user_per_second: u32,
    /// 同時處理的請求上限。認得出帳號的與其餘的各有這麼多名額，未登入的洪水占不到使用者的名額。
    pub max_concurrent: usize,
}

impl Default for ApiLimits {
    fn default() -> Self {
        Self {
            ip_burst: 1000,
            ip_per_second: 50,
            user_burst: 300,
            user_per_second: 10,
            max_concurrent: 512,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum IpKey {
    Api(String),
    Ready(String),
}

pub(crate) struct ApiLimiter {
    ips: DefaultKeyedRateLimiter<IpKey>,
    users: DefaultKeyedRateLimiter<Uuid>,
    /// 最近由資料庫確認過的 session（token 雜湊）屬於哪個帳號。只用來分配額度，不能當成授權依據。
    sessions: Mutex<HashMap<[u8; 32], (Uuid, Instant)>>,
    user_slots: Semaphore,
    other_slots: Semaphore,
    trusted_proxies: Vec<Cidr>,
}

fn quota(burst: u32, per_second: u32) -> Quota {
    let at_least_one = |n| NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN);
    Quota::per_second(at_least_one(per_second)).allow_burst(at_least_one(burst))
}

fn reject(error: ApiError, wait: Duration) -> Box<Response> {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    let mut res = error.into_response();
    res.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(seconds.max(1)));
    Box::new(res)
}

fn check<K: Clone + Eq + Hash>(
    limiter: &DefaultKeyedRateLimiter<K>,
    key: &K,
) -> Result<(), Box<Response>> {
    limiter
        .check_key(key)
        .map_err(|denied| reject(RATE_LIMITED, denied.wait_time_from(limiter.clock().now())))
}

impl ApiLimiter {
    pub(crate) fn new(limits: ApiLimits, trusted_proxies: Vec<Cidr>) -> Self {
        let slots = limits.max_concurrent.min(Semaphore::MAX_PERMITS);
        Self {
            ips: RateLimiter::keyed(quota(limits.ip_burst, limits.ip_per_second)),
            users: RateLimiter::keyed(quota(limits.user_burst, limits.user_per_second)),
            sessions: Mutex::default(),
            user_slots: Semaphore::new(slots),
            other_slots: Semaphore::new(slots),
            trusted_proxies,
        }
    }

    /// 放行時回傳處理名額，請求處理完才能放掉；不受限的路徑回傳 `None`。
    ///
    /// `/ready` 只限頻率且額度獨立：備援監控靠它判斷主站是否存活，不能因為 API 忙碌而失敗。
    pub(crate) fn admit(
        &self,
        req: &Request,
    ) -> Result<Option<SemaphorePermit<'_>>, Box<Response>> {
        let path = req.uri().path();
        if path == "/ready" {
            check(&self.ips, &IpKey::Ready(self.client(req)))?;
            return Ok(None);
        }
        if !is_api_path(path) {
            return Ok(None);
        }
        let slots = match self.known_user(req) {
            Some(user) => {
                check(&self.users, &user)?;
                &self.user_slots
            }
            None => {
                check(&self.ips, &IpKey::Api(self.client(req)))?;
                &self.other_slots
            }
        };
        slots
            .try_acquire()
            .map(Some)
            .map_err(|_| reject(SERVER_BUSY, Duration::from_secs(1)))
    }

    /// 資料庫確認過 session 有效之後呼叫，之後同一個 session 的請求改算在帳號上。
    pub(crate) fn remember(&self, token_hash: [u8; 32], user: Uuid) {
        lock(&self.sessions).insert(token_hash, (user, Instant::now()));
    }

    fn known_user(&self, req: &Request) -> Option<Uuid> {
        let hash = auth::session_token_hash(req.headers())?;
        lock(&self.sessions).get(&hash).map(|(user, _)| *user)
    }

    fn client(&self, req: &Request) -> String {
        let peer: Option<IpAddr> = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip());
        let forwarded_for = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok());
        client_ip::client_key(peer, forwarded_for, &self.trusted_proxies)
    }

    fn sweep(&self, now: Instant) {
        self.ips.retain_recent();
        self.users.retain_recent();
        lock(&self.sessions)
            .retain(|_, (_, seen)| now.saturating_duration_since(*seen) < SESSION_IDLE);
    }
}

/// 定期清掉閒置的來源與 session，記憶體才不會隨不同 IP 無限成長。
pub(crate) fn spawn_cleanup(state: &AppState) {
    let limiter = state.api_limiter.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(CLEANUP_EVERY).await;
            limiter.sweep(Instant::now());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_sessions_are_forgotten_and_recent_ones_kept() {
        let limiter = ApiLimiter::new(ApiLimits::default(), vec![]);
        limiter.remember([1; 32], Uuid::new_v4());
        let now = Instant::now();
        limiter.sweep(now);
        assert_eq!(lock(&limiter.sessions).len(), 1);
        limiter.sweep(now + SESSION_IDLE);
        assert_eq!(lock(&limiter.sessions).len(), 0);
    }
}
