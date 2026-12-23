mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{Router, http::StatusCode};
use common::*;
use socrates_chat_backend::api_limit::ApiLimits;
use sqlx::{PgPool, postgres::PgConnectOptions, postgres::PgPoolOptions};
use tower::ServiceExt;

const P95_LIMIT: Duration = Duration::from_millis(1000);

const PATHS: [&str; 3] = ["/api/me", "/api/conversations", "/api/points"];

fn env_list(name: &str, default: &[usize]) -> Vec<usize> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| {
            v.split(',')
                .map(|p| p.trim().parse().expect("invalid list value"))
                .collect()
        })
        .unwrap_or_else(|| default.to_vec())
}

struct Outcome {
    requests: usize,
    errors: usize,
    p50: Duration,
    p95: Duration,
    rps: f64,
}

impl Outcome {
    fn healthy(&self) -> bool {
        self.errors == 0 && self.requests > 0 && self.p95 <= P95_LIMIT
    }
}

async fn drive(app: &Router, cookie: &str, users: usize, total: usize) -> Outcome {
    let next = Arc::new(AtomicUsize::new(0));
    let errors = Arc::new(AtomicUsize::new(0));
    let started = Instant::now();
    let mut tasks = Vec::new();
    for _ in 0..users {
        let (app, cookie, next, errors) = (
            app.clone(),
            cookie.to_string(),
            next.clone(),
            errors.clone(),
        );
        tasks.push(tokio::spawn(async move {
            let mut latencies = Vec::new();
            loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                if n >= total {
                    break;
                }
                let at = Instant::now();
                let ok = matches!(
                    app.clone()
                        .oneshot(get(PATHS[n % PATHS.len()], Some(&cookie)))
                        .await,
                    Ok(res) if res.status() == StatusCode::OK
                );
                // flaky-ok: 壓測測量工具（#[ignore]，不進 CI）；時間只用來印出表格，沒有任何通過／失敗的斷言，機器變慢只會讓數字變差
                latencies.push(at.elapsed());
                if !ok {
                    errors.fetch_add(1, Ordering::Relaxed);
                }
            }
            latencies
        }));
    }
    let mut all: Vec<Duration> = Vec::new();
    for task in tasks {
        all.extend(task.await.unwrap());
    }
    // flaky-ok: 壓測測量工具（#[ignore]，不進 CI）；時間只用來印出表格，沒有任何通過／失敗的斷言，機器變慢只會讓數字變差
    let elapsed = started.elapsed().as_secs_f64();
    all.sort();
    let at = |q: f64| {
        all.get(((all.len() as f64) * q) as usize)
            .or(all.last())
            .copied()
            .unwrap_or_default()
    };
    Outcome {
        requests: all.len(),
        errors: errors.load(Ordering::Relaxed),
        p50: at(0.50),
        p95: at(0.95),
        rps: all.len() as f64 / elapsed,
    }
}

async fn measure(options: PgConnectOptions) {
    let total: usize = std::env::var("LOAD_REQUESTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    let sizes = env_list("LOAD_POOL_SIZES", &[2, 5, 10, 20, 40]);
    let levels = env_list("LOAD_CONCURRENCY", &[25, 100, 400, 800, 1600]);

    let setup = PgPoolOptions::new()
        .max_connections(5)
        .connect_with(options.clone())
        .await
        .unwrap();
    let cookie = seed_actors(&test_app(setup)).await.student;

    println!("pool  users  requests  errors  p50(ms)  p95(ms)   req/s  status");
    let mut best: Vec<(usize, usize)> = Vec::new();
    for &size in &sizes {
        let pool: PgPool = PgPoolOptions::new()
            .max_connections(size as u32)
            .connect_with(options.clone())
            .await
            .unwrap();
        // 量的是連線池，不能被頻率與並發上限擋下
        let mut config = test_config();
        config.api_limits = ApiLimits {
            ip_burst: u32::MAX,
            ip_per_second: u32::MAX,
            user_burst: u32::MAX,
            user_per_second: u32::MAX,
            max_concurrent: usize::MAX,
        };
        let app = test_app_with_config(pool, FakeAi::with(vec![]), config);
        for path in PATHS {
            let res = app.clone().oneshot(get(path, Some(&cookie))).await.unwrap();
            assert_eq!(
                res.status(),
                StatusCode::OK,
                "{path} should work before load"
            );
        }
        let mut highest = 0;
        for &users in &levels {
            let o = drive(&app, &cookie, users, total).await;
            println!(
                "{size:>4}  {users:>5}  {:>8}  {:>6}  {:>7.1}  {:>7.1}  {:>6.0}  {}",
                o.requests,
                o.errors,
                o.p50.as_secs_f64() * 1000.0,
                o.p95.as_secs_f64() * 1000.0,
                o.rps,
                if o.healthy() { "ok" } else { "DEGRADED" }
            );
            if o.healthy() {
                highest = users;
            } else {
                break;
            }
        }
        best.push((size, highest));
    }
    println!("\n連線池上限 → 仍然正常的最高併發使用者數（p95 ≤ 1s 且零錯誤）：");
    for (size, highest) in best {
        println!("  {size:>3} → {highest}");
    }
}

#[sqlx::test]
#[ignore = "壓力測量，手動執行：cargo test --test pool_load -- --ignored --nocapture"]
async fn find_highest_sustainable_load_per_pool_size(pool: PgPool) {
    let options: PgConnectOptions = (*pool.connect_options()).clone();
    // 在自己的多執行緒 runtime 執行：sqlx::test 預設的單執行緒 runtime 會讓 CPU 先成為瓶頸，量不到連線池。
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(measure(options));
    })
    .join()
    .unwrap();
}
