use std::{sync::Arc, time::Duration};

use socrates_chat_backend::observability::{
    diagnostics,
    metrics::{CounterVec, HTTP_DURATION_BUCKETS, Histogram, HistogramVec, MAX_SERIES, Metrics},
    telemetry::TraceContext,
};

const ZERO_TRACE_ID: &str = "00000000000000000000000000000000";
const ZERO_SPAN_ID: &str = "0000000000000000";

fn is_lower_hex(s: &str, expected_len: usize) -> bool {
    s.len() == expected_len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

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

    let out = m.render_recorded();
    assert!(out.contains(
        "socrates_http_requests_total{method=\"GET\",route=\"/api/topics\",status_class=\"2xx\"} 1"
    ));
    assert!(out.contains(
        "socrates_http_requests_total{method=\"GET\",route=\"/api/topics\",status_class=\"5xx\"} 1"
    ));
    assert!(out.contains(r#"route="/api/weird\"path\\line\nbreak""#));

    assert!(out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"0.025\"} 0"
    ));
    assert!(out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"0.05\"} 1"
    ));
    assert!(out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"1\"} 1"
    ));
    assert!(out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"2.5\"} 2"
    ));
    assert!(out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/api/topics\",le=\"+Inf\"} 2"
    ));
    assert!(out.contains(
        "socrates_http_request_duration_seconds_count{method=\"GET\",route=\"/api/topics\"} 2"
    ));
    assert!(out.contains(
        "socrates_http_request_duration_seconds_sum{method=\"GET\",route=\"/api/topics\"} 1.242"
    ));
    assert!(out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"POST\",route=\"/api/weird\\\"path\\\\line\\nbreak\",le=\"30\"} 0"
    ));
    assert!(out.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"POST\",route=\"/api/weird\\\"path\\\\line\\nbreak\",le=\"+Inf\"} 1"
    ));
}

#[test]
fn cardinality_cap_aggregates_excess_series_into_overflow_bucket() {
    let vec = CounterVec::new(&["route"]);
    let total = MAX_SERIES + 50;
    for i in 0..total {
        vec.inc(&[&format!("/route/{i}")]);
    }
    assert_eq!(vec.series_len(), MAX_SERIES);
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
    assert_eq!(hvec.series_len(), MAX_SERIES);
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
fn parses_valid_w3c_traceparent_and_creates_child_span() {
    let upstream_trace = "4bf92f3577b34da6a3ce929d0e0e4736";
    let upstream_parent = "00f067aa0ba902b7";
    let header = format!("00-{upstream_trace}-{upstream_parent}-01");
    let ctx = TraceContext::from_traceparent(Some(&header));

    assert_eq!(ctx.trace_id, upstream_trace);
    assert_eq!(ctx.parent_span_id.as_deref(), Some(upstream_parent));
    assert_eq!(ctx.trace_flags, 0x01);
    assert_eq!(ctx.span_id.len(), 16);
    assert_ne!(ctx.span_id, upstream_parent);
    assert_ne!(ctx.span_id, ZERO_SPAN_ID);
    assert_eq!(
        ctx.traceparent(),
        format!("00-{upstream_trace}-{}-01", ctx.span_id)
    );
}

#[test]
fn supports_future_traceparent_versions_with_extra_fields() {
    let upstream_trace = "4bf92f3577b34da6a3ce929d0e0e4736";
    let upstream_parent = "00f067aa0ba902b7";
    let header = format!("01-{upstream_trace}-{upstream_parent}-00-extra-field");
    let ctx = TraceContext::from_traceparent(Some(&header));

    assert_eq!(ctx.trace_id, upstream_trace);
    assert_eq!(ctx.parent_span_id.as_deref(), Some(upstream_parent));
    assert_eq!(ctx.trace_flags, 0x00);
}

#[test]
fn rejects_malformed_or_zero_traceparent_headers() {
    let invalid = [
        None,
        Some(""),
        Some("not-a-traceparent"),
        // version ff is reserved/invalid per W3C spec
        Some("ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"),
        // version 00 does not allow extra segments
        Some("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01-extra"),
        // uppercase hex is invalid per W3C spec
        Some("00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01"),
        // all-zero trace-id
        Some("00-00000000000000000000000000000000-00f067aa0ba902b7-01"),
        // all-zero parent-id
        Some("00-4bf92f3577b34da6a3ce929d0e0e4736-0000000000000000-01"),
        // wrong lengths
        Some("00-4bf92f35-00f067aa0ba902b7-01"),
        Some("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa-01"),
        Some("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-1"),
    ];
    for raw in invalid {
        let ctx = TraceContext::from_traceparent(raw);
        assert!(
            ctx.parent_span_id.is_none(),
            "expected fallback root for {raw:?}"
        );
        assert!(is_lower_hex(&ctx.trace_id, 32));
        assert_ne!(ctx.trace_id, ZERO_TRACE_ID);
        assert!(is_lower_hex(&ctx.span_id, 16));
        assert_ne!(ctx.span_id, ZERO_SPAN_ID);
    }
}

#[tokio::test]
async fn flushing_does_not_reserve_capacity_for_new_writes() {
    let first = diagnostics::try_acquire_pending_write_for_test().unwrap();
    let pending = diagnostics::begin_pending_write_for_test();
    let mut flushing = Box::pin(diagnostics::flush());
    assert!(futures_util::poll!(flushing.as_mut()).is_pending());
    let second = diagnostics::try_acquire_pending_write_for_test()
        .expect("flushing must not discard a concurrent event by reserving capacity");
    drop(second);
    drop(first);
    drop(pending);
    flushing.await;
}
