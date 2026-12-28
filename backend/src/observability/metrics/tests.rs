use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use axum::http::{HeaderMap, HeaderValue, header};

use super::{
    Metrics,
    http::{constant_time_eq_sha256, extract_bearer_token},
    series::{
        CounterVec, HTTP_DURATION_BUCKETS, Histogram, HistogramVec, MAX_SERIES, ShardedGauge,
        read_lock,
    },
};

#[test]
fn counter_histogram_and_label_escaping_render_valid_prometheus() {
    let m = Metrics::new();
    m.record_http_request("GET", "/api/topics", 200, Duration::from_millis(42), None);
    m.record_http_request(
        "GET",
        "/api/topics",
        500,
        Duration::from_millis(1200),
        Some("internal"),
    );
    m.record_http_request(
        "POST",
        "/api/weird\"path\\line\nbreak",
        400,
        Duration::from_secs(45),
        Some("bad_request"),
    );

    let mut out = String::new();
    m.http_requests_total
        .render(&mut out, "socrates_http_requests_total", "help");
    assert!(out.contains(
        "socrates_http_requests_total{method=\"GET\",route=\"/api/topics\",status_class=\"2xx\"} 1"
    ));
    assert!(out.contains(
        "socrates_http_requests_total{method=\"GET\",route=\"/api/topics\",status_class=\"5xx\"} 1"
    ));
    assert!(out.contains(r#"route="/api/weird\"path\\line\nbreak""#));

    let mut hist_out = String::new();
    m.http_request_duration_seconds.render(
        &mut hist_out,
        "socrates_http_request_duration_seconds",
        "help",
    );
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"0.025\"} 0"
    ));
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"0.05\"} 1"
    ));
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"1\"} 1"
    ));
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"2.5\"} 2"
    ));
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"+Inf\"} 2"
    ));
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_count{method=\"GET\",route=\"/api/topics\"} 2"
    ));
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_sum{method=\"GET\",route=\"/api/topics\"} 1.242"
    ));
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"POST\",route=\"/api/weird\\\"path\\\\line\\nbreak\",le=\"30\"} 0"
    ));
    assert!(hist_out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"POST\",route=\"/api/weird\\\"path\\\\line\\nbreak\",le=\"+Inf\"} 1"
    ));
}

#[test]
fn in_flight_and_background_job_guards_clean_up_on_drop_and_panic() {
    let m = Arc::new(Metrics::new());
    {
        let _g1 = m.track_http_in_flight();
        let _g2 = m.track_http_in_flight();
        assert_eq!(m.http_requests_in_flight.load(Ordering::Relaxed), 2);
    }
    assert_eq!(m.http_requests_in_flight.load(Ordering::Relaxed), 0);

    let job = m.track_background_job("summary");
    job.finish("ok");

    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _job = m.track_background_job("reply");
        panic!("boom");
    }));

    let mut jobs = String::new();
    m.background_jobs_in_flight
        .render(&mut jobs, "socrates_background_jobs_in_flight", "help");
    assert!(jobs.contains("socrates_background_jobs_in_flight{job=\"summary\"} 0"));
    assert!(jobs.contains("socrates_background_jobs_in_flight{job=\"reply\"} 0"));

    let mut totals = String::new();
    m.background_jobs_total
        .render(&mut totals, "socrates_background_jobs_total", "help");
    assert!(totals.contains("socrates_background_jobs_total{job=\"summary\",outcome=\"ok\"} 1"));
    assert!(totals.contains("socrates_background_jobs_total{job=\"reply\",outcome=\"aborted\"} 1"));
}

#[test]
fn cardinality_cap_aggregates_excess_series_into_overflow_bucket() {
    let vec = CounterVec::new(&["route"]);
    let total = MAX_SERIES + 50;
    for i in 0..total {
        vec.inc(&[&format!("/route/{i}")]);
    }
    assert_eq!(read_lock(&vec.inner.series).len(), MAX_SERIES);
    let mut out = String::new();
    vec.render(&mut out, "test_requests_total", "help");
    assert!(
        out.contains("test_requests_total{route=\"<overflow>\"} 51"),
        "expected overflow bucket with exact aggregated count: {out}"
    );

    let hvec = HistogramVec::new(&["route"], HTTP_DURATION_BUCKETS);
    for i in 0..total {
        hvec.observe(&[&format!("/route/{i}")], Duration::from_millis(10));
    }
    assert_eq!(read_lock(&hvec.inner.series).len(), MAX_SERIES);
    let mut hout = String::new();
    hvec.render(&mut hout, "test_duration_seconds", "help");
    assert!(hout.contains("test_duration_seconds_count{route=\"<overflow>\"} 51"));
}

#[test]
fn histogram_inf_bucket_always_matches_count() {
    let hist = Arc::new(Histogram::new(HTTP_DURATION_BUCKETS));
    let writer = {
        let hist = Arc::clone(&hist);
        std::thread::spawn(move || {
            for i in 0..2000u64 {
                hist.observe(Duration::from_millis(i % 500));
            }
        })
    };
    for _ in 0..200 {
        let mut out = String::new();
        hist.render(&mut out, "h", &["route"], &["/health"]);
        let inf = out
            .lines()
            .find(|l| l.contains("le=\"+Inf\""))
            .and_then(|l| l.split_whitespace().last())
            .unwrap();
        let count = out
            .lines()
            .find(|l| l.starts_with("h_count"))
            .and_then(|l| l.split_whitespace().last())
            .unwrap();
        assert_eq!(inf, count, "histogram +Inf must equal _count: {out}");
    }
    writer.join().unwrap();
}

#[test]
fn bearer_token_extraction_is_case_insensitive_on_scheme() {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("bearer my-token"),
    );
    assert_eq!(extract_bearer_token(&headers), Some("my-token"));

    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("BEARER My-Case-Token"),
    );
    assert_eq!(extract_bearer_token(&headers), Some("My-Case-Token"));

    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("Basic dXNlcjpwYXNz"),
    );
    assert_eq!(extract_bearer_token(&headers), None);

    headers.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer "));
    assert_eq!(extract_bearer_token(&headers), None);
}

#[test]
fn sharded_gauge_clamps_cross_shard_transient_negative_sum_to_zero() {
    let gauge = ShardedGauge::new();
    // 模擬執行緒 A 在分片 0 加 1、任務移至執行緒 B 在分片 1 減 1，而讀取端先看到分片 1 減 1
    gauge.shards[1].0.fetch_sub(1, Ordering::Relaxed);
    assert_eq!(gauge.load(Ordering::Relaxed), 0);
    gauge.shards[0].0.fetch_add(1, Ordering::Relaxed);
    assert_eq!(gauge.load(Ordering::Relaxed), 0);
    gauge.shards[0].0.fetch_add(2, Ordering::Relaxed);
    assert_eq!(gauge.load(Ordering::Relaxed), 2);
}

#[test]
fn constant_time_sha256_comparison_checks_exact_equality() {
    assert!(constant_time_eq_sha256(b"secret-token", b"secret-token"));
    assert!(!constant_time_eq_sha256(b"secret-token", b"secret-tokeN"));
    assert!(!constant_time_eq_sha256(b"secret-token", b""));
    assert!(!constant_time_eq_sha256(b"", b"secret-token"));
}
