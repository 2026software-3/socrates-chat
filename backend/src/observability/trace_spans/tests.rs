use std::{sync::atomic::Ordering, time::Duration};

use chrono::Utc;

use crate::{mutex::lock, observability::telemetry::TraceContext};

use super::{
    CaptureConfig, Collector, MAX_SPANS_PER_TRACE,
    capture::{HourlyCap, SpanRecord, rows_for, should_keep},
    is_ignored_route,
};

fn record(n: usize) -> SpanRecord {
    SpanRecord {
        span_id: format!("{n:016x}"),
        parent_span_id: None,
        component: "ai",
        operation: "reply",
        target: None,
        started_at: Utc::now(),
        duration_ms: 1,
        failure: None,
    }
}

#[test]
fn collector_keeps_at_most_the_limit_including_the_request_root() {
    let collector = Collector::default();
    for n in 0..150 {
        collector.push(record(n));
    }
    assert_eq!(lock(&collector.spans).len(), MAX_SPANS_PER_TRACE - 1);
    assert!(collector.truncated.load(Ordering::Relaxed));
    let trace = TraceContext::new_root();
    let rows = rows_for(
        &collector,
        &trace,
        "/api/x",
        200,
        false,
        Duration::from_millis(5),
        Utc::now(),
    );
    assert_eq!(rows.len(), MAX_SPANS_PER_TRACE);
    assert!(rows[0].truncated);
    assert_eq!(rows[0].span_count, Some(MAX_SPANS_PER_TRACE as i32));
}

#[test]
fn keep_rules_match_the_spec() {
    let config = CaptureConfig {
        slow_threshold: Duration::from_millis(2000),
        sample_percent: 1,
    };
    let fast = Duration::from_millis(30);
    assert!(!should_keep(&config, 200, false, fast, 50));
    assert!(should_keep(&config, 500, false, fast, 50), "5xx");
    assert!(should_keep(&config, 200, true, fast, 50), "診斷失敗事件");
    assert!(
        should_keep(&config, 200, false, Duration::from_millis(2000), 50),
        "慢請求"
    );
    assert!(!should_keep(
        &config,
        200,
        false,
        Duration::from_millis(1999),
        50
    ));
    assert!(should_keep(&config, 200, false, fast, 0), "隨機 1%");
    assert!(!should_keep(&config, 200, false, fast, 1));
}

#[test]
fn hourly_cap_resets_each_hour() {
    let cap = HourlyCap::new();
    assert!((0..3).all(|_| cap.take(10, 3)));
    assert!(!cap.take(10, 3));
    assert!(cap.take(11, 3));
}

#[test]
fn capture_config_parses_and_rejects_bad_values() {
    let default = CaptureConfig::parse(None, Some("  ")).unwrap();
    assert_eq!(default, CaptureConfig::default());
    let custom = CaptureConfig::parse(Some("0"), Some("100")).unwrap();
    assert_eq!(custom.slow_threshold, Duration::ZERO);
    assert_eq!(custom.sample_percent, 100);
    for bad in ["-1", "1.5", "abc", "3600001"] {
        assert!(CaptureConfig::parse(Some(bad), None).is_err(), "{bad}");
    }
    for bad in ["101", "-1", "x"] {
        assert!(CaptureConfig::parse(None, Some(bad)).is_err(), "{bad}");
    }
}

#[test]
fn ignored_route_matcher_matches_expected_routes() {
    for route in ["/health", "/ready", "/api/admin/metrics"] {
        assert!(is_ignored_route(route), "{route}");
    }
    assert!(!is_ignored_route("/api/conversations"));
    assert!(!is_ignored_route("/api/me"));
}
