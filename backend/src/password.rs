use std::{
    num::NonZero,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{Sender, channel},
    },
};

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use rand::Rng;

use crate::mutex::lock;

pub const MIN_LENGTH: usize = 8;
pub const MAX_LENGTH: usize = 128;

/// 臨時密碼字元集：32 個字元，去掉容易混淆的 `0/O`、`1/I/L`（256 可被 32 整除，取樣沒有偏差）。
const TEMP_ALPHABET: &[u8; 32] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789a";
const TEMP_LENGTH: usize = 12;

/// 以 Argon2id 雜湊密碼，回傳 PHC 字串。
pub fn hash(password: &str) -> Result<String, argon2::password_hash::Error> {
    Ok(Argon2::default()
        .hash_password(password.as_bytes())?
        .to_string())
}

/// 驗證密碼；雜湊格式不合也視為不符。
pub fn verify(password: &str, hash: &str) -> bool {
    Argon2::default()
        .verify_password(password.as_bytes(), hash)
        .is_ok()
}

/// 雜湊工作執行緒的上限。Argon2 預設每次要 19 MiB 的記憶體，同時進行的份數就是記憶體峰值的主要來源
/// （課堂開始時一整班同時登入）；超過 CPU 核心數的並行也不會更快（受記憶體頻寬限制），只會多佔記憶體。
const MAX_HASH_WORKERS: usize = 4;

type Job = Box<dyn FnOnce() + Send>;

#[cfg(test)]
pub(crate) static PEAK_IN_FLIGHT: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
static IN_FLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 測試用：記錄同時在跑的雜湊工作數與歷史峰值；以 Drop 遞減，工作 panic 也會歸還。
#[cfg(test)]
struct InFlight;

#[cfg(test)]
impl InFlight {
    fn enter() -> Self {
        use std::sync::atomic::Ordering::SeqCst;
        let now = IN_FLIGHT.fetch_add(1, SeqCst) + 1;
        PEAK_IN_FLIGHT.fetch_max(now, SeqCst);
        Self
    }
}

#[cfg(test)]
impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn hash_pool() -> &'static Sender<Job> {
    static POOL: OnceLock<Sender<Job>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        let workers = std::thread::available_parallelism()
            .map_or(2, NonZero::get)
            .clamp(1, MAX_HASH_WORKERS);
        for i in 0..workers {
            let rx = Arc::clone(&rx);
            // 固定的執行緒各自重用同一塊配置器記憶體：峰值是 workers × 19 MiB，不會隨登入並行度成長
            let spawned = std::thread::Builder::new()
                .name(format!("argon2-{i}"))
                .spawn(move || {
                    loop {
                        // 鎖只在等下一個工作時持有；`let` 結束就放開，工作本身要能同時跑
                        let next = lock(&rx).recv();
                        let Ok(job) = next else { break };
                        let _ = catch_unwind(AssertUnwindSafe(job));
                    }
                });
            debug_assert!(spawned.is_ok(), "failed to spawn argon2 worker");
        }
        tx
    })
}

/// 在專用的雜湊執行緒池上執行密碼雜湊或驗證，不佔用 tokio 的 blocking 執行緒池。
/// 工作 panic 或執行緒池不可用時回傳 `None`。
pub async fn run_hashing<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let job: Job = Box::new(move || {
        #[cfg(test)]
        let _in_flight = InFlight::enter();
        let _ = done_tx.send(f());
    });
    hash_pool().send(job).ok()?;
    done_rx.await.ok()
}

/// 產生隨機臨時密碼（12 字元，約 60 位元）。
pub fn generate_temporary() -> String {
    let mut bytes = [0u8; TEMP_LENGTH];
    rand::rng().fill_bytes(&mut bytes);
    bytes
        .iter()
        .map(|b| TEMP_ALPHABET[(*b % 32) as usize] as char)
        .collect()
}

pub fn is_acceptable(password: &str) -> bool {
    let n = password.chars().count();
    (MIN_LENGTH..=MAX_LENGTH).contains(&n)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一整班同時登入：大量並行的驗證不會同時展開超過上限的 Argon2 記憶體，且每個結果都正確。
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_hashing_is_bounded_and_correct() {
        let correct = generate_temporary();
        let mut wrong = generate_temporary();
        while wrong == correct {
            wrong = generate_temporary();
        }
        let good = hash(&correct).expect("hash");
        let mut tasks = Vec::new();
        for i in 0..48 {
            let good = good.clone();
            let pw = if i % 2 == 0 {
                correct.clone()
            } else {
                wrong.clone()
            };
            tasks.push(tokio::spawn(async move {
                (i, run_hashing(move || verify(&pw, &good)).await)
            }));
        }
        for t in tasks {
            let (i, res) = t.await.expect("task");
            assert_eq!(res, Some(i % 2 == 0), "verify result for task {i}");
        }
        let peak = PEAK_IN_FLIGHT.load(std::sync::atomic::Ordering::SeqCst);
        assert!(
            (1..=MAX_HASH_WORKERS).contains(&peak),
            "peak concurrency {peak}"
        );
    }

    #[tokio::test]
    async fn a_panicking_job_does_not_kill_the_pool() {
        let res: Option<u8> = run_hashing(|| panic!("boom")).await;
        assert_eq!(res, None);
        assert_eq!(run_hashing(|| 7u8).await, Some(7));
    }
}
