use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use uuid::Uuid;

use crate::mutex::lock;

/// 每個教師在一個時間窗內最多可呼叫幾次 AI 翻譯。
pub const TRANSLATION_MAX: usize = 30;
pub const TRANSLATION_WINDOW: Duration = Duration::from_secs(600);
const SWEEP_ABOVE: usize = 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub used: usize,
    pub max: usize,
    pub window: Duration,
    pub resets_in: Option<Duration>,
}

pub struct UserLimiter {
    max: usize,
    window: Duration,
    hits: Mutex<HashMap<Uuid, VecDeque<Instant>>>,
}

impl Default for UserLimiter {
    fn default() -> Self {
        Self::new(TRANSLATION_MAX, TRANSLATION_WINDOW)
    }
}

impl UserLimiter {
    pub fn new(max: usize, window: Duration) -> Self {
        Self {
            max,
            window,
            hits: Mutex::default(),
        }
    }

    /// 還有額度就記一次並回傳那筆記錄（之後可交給 `refund`）；額度用完回傳 `None`（不記錄）。
    pub fn try_acquire(&self, user: Uuid) -> Option<Instant> {
        let now = Instant::now();
        self.try_acquire_at(user, now).then_some(now)
    }

    /// 退回 `try_acquire` 給的那一筆額度（翻譯失敗時：沒有得到譯文，不該讓重試把額度燒光）。
    /// 退的是自己那一筆，不是該使用者最近一筆：同一人的請求重疊時，別的請求的額度不受影響。
    /// 該筆已經過期被清掉就什麼都不做。
    pub fn refund(&self, user: Uuid, slot: Instant) {
        if let Some(queue) = lock(&self.hits).get_mut(&user)
            && let Some(i) = queue.iter().position(|t| *t == slot)
        {
            queue.remove(i);
        }
    }

    /// 目前時間窗內已用的次數，以及最早那一筆還要多久才過期（也就是多久後會空出一個額度）；沒有記錄時為 `None`。
    pub fn snapshot(&self, user: Uuid) -> Snapshot {
        self.snapshot_at(user, Instant::now())
    }

    fn snapshot_at(&self, user: Uuid, now: Instant) -> Snapshot {
        let hits = lock(&self.hits);
        let live = |t: &&Instant| now.saturating_duration_since(**t) < self.window;
        let queue = hits.get(&user);
        let used = queue.map_or(0, |q| q.iter().filter(live).count());
        let resets_in = queue.and_then(|q| q.iter().find(live)).map(|oldest| {
            self.window
                .saturating_sub(now.saturating_duration_since(*oldest))
        });
        Snapshot {
            used,
            max: self.max,
            window: self.window,
            resets_in,
        }
    }

    fn try_acquire_at(&self, user: Uuid, now: Instant) -> bool {
        let expired = |t: &Instant| now.saturating_duration_since(*t) >= self.window;
        let mut hits = lock(&self.hits);
        if hits.len() > SWEEP_ABOVE {
            hits.retain(|_, q| q.back().is_some_and(|t| !expired(t)));
        }
        let queue = hits.entry(user).or_default();
        while queue.front().is_some_and(expired) {
            queue.pop_front();
        }
        if queue.len() >= self.max {
            return false;
        }
        queue.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_max_per_window_then_recovers() {
        let limiter = UserLimiter::new(2, Duration::from_secs(60));
        let user = Uuid::new_v4();
        let t0 = Instant::now();
        assert!(limiter.try_acquire_at(user, t0));
        assert!(limiter.try_acquire_at(user, t0 + Duration::from_secs(1)));
        assert!(!limiter.try_acquire_at(user, t0 + Duration::from_secs(2)));
        assert!(limiter.try_acquire_at(user, t0 + Duration::from_secs(61)));
        assert!(limiter.try_acquire_at(user, t0 + Duration::from_secs(62)));
        assert!(!limiter.try_acquire_at(user, t0 + Duration::from_secs(63)));
        assert!(limiter.try_acquire_at(user, t0 + Duration::from_secs(121)));
        assert!(!limiter.try_acquire_at(user, t0 + Duration::from_secs(121)));
    }

    #[test]
    fn snapshot_reports_live_usage_and_when_the_oldest_slot_frees() {
        let limiter = UserLimiter::new(3, Duration::from_secs(60));
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let t0 = Instant::now();
        assert_eq!(limiter.snapshot_at(a, t0).used, 0);
        assert_eq!(limiter.snapshot_at(a, t0).resets_in, None);
        assert!(limiter.try_acquire_at(a, t0));
        assert!(limiter.try_acquire_at(a, t0 + Duration::from_secs(20)));
        let s = limiter.snapshot_at(a, t0 + Duration::from_secs(30));
        assert_eq!((s.used, s.max), (2, 3));
        assert_eq!(s.resets_in, Some(Duration::from_secs(30)));
        let s = limiter.snapshot_at(a, t0 + Duration::from_secs(70));
        assert_eq!(s.used, 1);
        assert_eq!(s.resets_in, Some(Duration::from_secs(10)));
        assert_eq!(limiter.snapshot_at(b, t0).used, 0, "別人不受影響");
    }

    #[test]
    fn refund_gives_back_the_slot_only_for_that_user() {
        let limiter = UserLimiter::new(1, Duration::from_secs(60));
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let now = Instant::now();
        assert!(limiter.try_acquire_at(a, now));
        assert!(limiter.try_acquire_at(b, now));
        limiter.refund(a, now);
        assert!(limiter.try_acquire_at(a, now));
        assert!(!limiter.try_acquire_at(b, now), "b was not refunded");
        limiter.refund(Uuid::new_v4(), now);
    }

    #[test]
    fn refund_with_overlapping_requests_keeps_the_other_requests_slot() {
        let limiter = UserLimiter::new(2, Duration::from_secs(60));
        let user = Uuid::new_v4();
        let t0 = Instant::now();
        assert!(limiter.try_acquire_at(user, t0));
        assert!(limiter.try_acquire_at(user, t0 + Duration::from_secs(30)));
        limiter.refund(user, t0);
        assert!(limiter.try_acquire_at(user, t0 + Duration::from_secs(61)));
        assert!(
            !limiter.try_acquire_at(user, t0 + Duration::from_secs(62)),
            "B (acquired at t0+30) still counts, so only one slot is free at t0+62"
        );
    }

    #[test]
    fn limits_each_user_separately() {
        let limiter = UserLimiter::new(1, Duration::from_secs(60));
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let now = Instant::now();
        assert!(limiter.try_acquire_at(a, now));
        assert!(!limiter.try_acquire_at(a, now));
        assert!(limiter.try_acquire_at(b, now));
    }
}
