use std::{
    fmt::Write as _,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, Instant},
};

use chrono::Utc;

use crate::AppState;

use super::series::{
    AI_DURATION_BUCKETS, CounterVec, GaugeVec, HTTP_DURATION_BUCKETS, HistogramVec,
    JOB_DURATION_BUCKETS, PROBE_DURATION_BUCKETS, ShardedGauge, write_metric_line,
    write_scalar_gauge,
};

#[doc(hidden)]
pub struct InFlightGuard {
    gauge: Arc<ShardedGauge>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.gauge.fetch_sub(1, Ordering::Relaxed);
    }
}

/// 借用版進行中請求 RAII 守衛：免 `Arc::clone`，同時保證在 `RequestGuard::disarm()` 後
/// 即使發生 panic 也會釋放 `http_requests_in_flight`；SSE 串流透過 `into_owned()` 交棒給 `StreamLog`。
#[doc(hidden)]
pub struct InFlightRef<'a> {
    metrics: &'a Metrics,
}

impl<'a> InFlightRef<'a> {
    #[inline]
    pub(crate) fn adopt(metrics: &'a Metrics) -> Self {
        Self { metrics }
    }

    #[inline]
    pub(crate) fn into_owned(self) -> InFlightGuard {
        let gauge = Arc::clone(&self.metrics.http_requests_in_flight);
        std::mem::forget(self);
        InFlightGuard { gauge }
    }
}

impl Drop for InFlightRef<'_> {
    fn drop(&mut self) {
        self.metrics.dec_http_in_flight();
    }
}

#[doc(hidden)]
pub struct BackgroundJobGuard {
    metrics: Arc<Metrics>,
    job: &'static str,
    gauge: Option<Arc<AtomicI64>>,
    started: Instant,
    finished: bool,
}

impl BackgroundJobGuard {
    #[doc(hidden)]
    pub fn finish(mut self, outcome: &'static str) {
        self.record(outcome);
    }

    fn record(&mut self, outcome: &'static str) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(g) = self.gauge.take() {
            g.fetch_sub(1, Ordering::Relaxed);
        }
        self.metrics.background_jobs_total.inc(&[self.job, outcome]);
        self.metrics
            .background_job_duration_seconds
            .observe(&[self.job], self.started.elapsed());
    }
}

impl Drop for BackgroundJobGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.record("aborted");
        }
    }
}

pub struct Metrics {
    pub(super) http_requests_in_flight: Arc<ShardedGauge>,
    pub(super) http_requests_total: CounterVec,
    pub(super) http_requests_aborted_total: CounterVec,
    http_request_errors_total: CounterVec,
    http_request_timeouts_total: CounterVec,
    pub(super) http_request_duration_seconds: HistogramVec,
    ai_requests_total: CounterVec,
    ai_retries_total: CounterVec,
    ai_request_duration_seconds: HistogramVec,
    pub(super) background_jobs_in_flight: GaugeVec,
    pub(super) background_jobs_total: CounterVec,
    background_job_duration_seconds: HistogramVec,
    service_probes_total: CounterVec,
    service_probe_duration_seconds: HistogramVec,
    translations_total: CounterVec,
    translation_duration_seconds: HistogramVec,
    book_source_lookups_total: CounterVec,
    complaint_mails_total: CounterVec,
    auth_events_total: CounterVec,
    diagnostic_writes_dropped_total: CounterVec,
    trace_spans_dropped_total: CounterVec,
    error_fingerprints_dropped_total: CounterVec,
    voice_service_requests_total: CounterVec,
    voice_turn_failures_total: CounterVec,
    voice_turn_funnel_total: CounterVec,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            http_requests_in_flight: Arc::new(ShardedGauge::new()),
            http_requests_total: CounterVec::new(&["method", "route", "status_class"]),
            http_requests_aborted_total: CounterVec::new(&["method", "route"]),
            http_request_errors_total: CounterVec::new(&["route", "error_code"]),
            http_request_timeouts_total: CounterVec::new(&["route"]),
            http_request_duration_seconds: HistogramVec::new(
                &["method", "route"],
                HTTP_DURATION_BUCKETS,
            ),
            ai_requests_total: CounterVec::new(&["function", "outcome"]),
            ai_retries_total: CounterVec::new(&["function"]),
            ai_request_duration_seconds: HistogramVec::new(&["function"], AI_DURATION_BUCKETS),
            background_jobs_in_flight: GaugeVec::new(&["job"]),
            background_jobs_total: CounterVec::new(&["job", "outcome"]),
            background_job_duration_seconds: HistogramVec::new(&["job"], JOB_DURATION_BUCKETS),
            service_probes_total: CounterVec::new(&["service", "outcome"]),
            service_probe_duration_seconds: HistogramVec::new(&["service"], PROBE_DURATION_BUCKETS),
            translations_total: CounterVec::new(&["provider", "outcome"]),
            translation_duration_seconds: HistogramVec::new(&["provider"], PROBE_DURATION_BUCKETS),
            book_source_lookups_total: CounterVec::new(&["provider", "outcome"]),
            complaint_mails_total: CounterVec::new(&["outcome"]),
            auth_events_total: CounterVec::new(&["method", "outcome"]),
            diagnostic_writes_dropped_total: CounterVec::new(&["anonymous"]),
            trace_spans_dropped_total: CounterVec::new(&["reason"]),
            error_fingerprints_dropped_total: CounterVec::new(&["reason"]),
            voice_service_requests_total: CounterVec::new(&["kind", "outcome"]),
            voice_turn_failures_total: CounterVec::new(&["reason"]),
            voice_turn_funnel_total: CounterVec::new(&["stage"]),
        }
    }

    #[doc(hidden)]
    pub fn track_http_in_flight(&self) -> InFlightGuard {
        self.http_requests_in_flight.fetch_add(1, Ordering::Relaxed);
        InFlightGuard {
            gauge: Arc::clone(&self.http_requests_in_flight),
        }
    }

    #[doc(hidden)]
    pub fn http_requests_in_flight_count(&self) -> i64 {
        self.http_requests_in_flight.load(Ordering::Relaxed)
    }

    #[inline]
    pub(crate) fn inc_http_in_flight(&self) {
        self.http_requests_in_flight.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    pub(crate) fn dec_http_in_flight(&self) {
        self.http_requests_in_flight.fetch_sub(1, Ordering::Relaxed);
    }

    #[doc(hidden)]
    pub fn record_http_request(
        &self,
        method: &str,
        route: &str,
        status: u16,
        duration: Duration,
        error_code: Option<&str>,
    ) {
        let class = status_class(status);
        self.http_requests_total.inc(&[method, route, class]);
        self.http_request_duration_seconds
            .observe(&[method, route], duration);
        if let Some(code) = error_code {
            self.http_request_errors_total.inc(&[route, code]);
        }
    }

    pub(crate) fn record_http_aborted(&self, method: &str, route: &str) {
        self.http_requests_aborted_total.inc(&[method, route]);
    }

    pub(crate) fn record_http_timeout(&self, route: &str) {
        self.http_request_timeouts_total.inc(&[route]);
    }

    pub(crate) fn record_ai(
        &self,
        function: &str,
        outcome: &str,
        retries: i32,
        duration: Duration,
    ) {
        self.ai_requests_total.inc(&[function, outcome]);
        if retries > 0 {
            self.ai_retries_total.inc_by(&[function], retries as u64);
        }
        self.ai_request_duration_seconds
            .observe(&[function], duration);
    }

    #[doc(hidden)]
    pub fn track_background_job(self: &Arc<Self>, job: &'static str) -> BackgroundJobGuard {
        let gauge = self.background_jobs_in_flight.get_or_create(&[job]);
        gauge.fetch_add(1, Ordering::Relaxed);
        BackgroundJobGuard {
            metrics: Arc::clone(self),
            job,
            gauge: Some(gauge),
            started: Instant::now(),
            finished: false,
        }
    }

    pub(crate) fn record_service_probe(&self, service: &str, outcome: &str, duration: Duration) {
        self.service_probes_total.inc(&[service, outcome]);
        self.service_probe_duration_seconds
            .observe(&[service], duration);
    }

    pub(crate) fn record_translation(&self, provider: &str, outcome: &str, duration: Duration) {
        self.translations_total.inc(&[provider, outcome]);
        self.translation_duration_seconds
            .observe(&[provider], duration);
    }

    pub(crate) fn record_book_source_lookup(&self, provider: &str, outcome: &str) {
        self.book_source_lookups_total.inc(&[provider, outcome]);
    }

    pub(crate) fn record_complaint_mail(&self, outcome: &str) {
        self.complaint_mails_total.inc(&[outcome]);
    }

    pub(crate) fn record_auth_event(&self, method: &str, outcome: &str) {
        self.auth_events_total.inc(&[method, outcome]);
    }

    /// 語音辨識／合成節點的每一次嘗試（重試算一次）。`kind` 是 `asr`／`tts`；
    /// `outcome` 是 `ok`、`client_error`（4xx 等請求本身被拒）、`server_error`（5xx 或逾時）、
    /// `unreachable`（連不上）、`no_node`（沒有可用節點，一個請求都沒送出）。
    pub(crate) fn record_voice_service_request(&self, kind: &str, outcome: &str) {
        self.voice_service_requests_total.inc(&[kind, outcome]);
    }

    /// 一輪語音回合失敗，`reason` 就是送給瀏覽器的 `socrates.turn.failed` 原因碼。
    pub(crate) fn record_voice_turn_failure(&self, reason: &str) {
        self.voice_turn_failures_total.inc(&[reason]);
    }

    /// 語音回合漏斗的一個階段（`stage` 見 `voice_orchestrator::funnel`）：每次說話走到哪一關。
    pub(crate) fn record_voice_turn_stage(&self, stage: &str) {
        self.voice_turn_funnel_total.inc(&[stage]);
    }

    pub(crate) fn record_diagnostic_write_dropped(&self, anonymous: bool) {
        self.diagnostic_writes_dropped_total
            .inc(&[if anonymous { "true" } else { "false" }]);
    }

    pub(crate) fn record_trace_span_dropped(&self, reason: &str) {
        self.trace_spans_dropped_total.inc(&[reason]);
    }

    pub(crate) fn record_error_fingerprint_dropped(&self, reason: &str, count: u64) {
        self.error_fingerprints_dropped_total
            .inc_by(&[reason], count);
    }

    /// 匯出符合 Prometheus Text Exposition Format 0.0.4 的所有指標。
    pub fn render(&self, state: &AppState) -> String {
        let mut out = String::with_capacity(4096);

        let _ = writeln!(out, "# HELP socrates_build_info Build version information.");
        let _ = writeln!(out, "# TYPE socrates_build_info gauge");
        write_metric_line(
            &mut out,
            "socrates_build_info",
            &["version"],
            std::slice::from_ref(&state.version),
            1,
        );

        let uptime = (Utc::now() - state.process_started_at).num_seconds().max(0);
        write_scalar_gauge(
            &mut out,
            "socrates_process_uptime_seconds",
            "Process uptime in seconds.",
            uptime,
        );

        write_scalar_gauge(
            &mut out,
            "socrates_maintenance_mode",
            "Whether maintenance mode is enabled in the cached flag (1=on, 0=off).",
            i64::from(state.maintenance.cached_is_on()),
        );

        write_scalar_gauge(
            &mut out,
            "socrates_last_cleanup_timestamp_seconds",
            "Unix timestamp of the last successful diagnostic retention cleanup (0 if never).",
            state.last_cleanup.load(Ordering::Relaxed),
        );

        let pool_size = i64::from(state.pool.size());
        let pool_idle = i64::try_from(state.pool.num_idle()).unwrap_or(i64::MAX);
        let pool_active = (pool_size - pool_idle).max(0);
        let pool_max = i64::from(state.pool.options().get_max_connections());
        let _ = writeln!(
            out,
            "# HELP socrates_db_pool_connections Database connection pool counts by state."
        );
        let _ = writeln!(out, "# TYPE socrates_db_pool_connections gauge");
        for (label, value) in [
            ("active", pool_active),
            ("idle", pool_idle),
            ("max", pool_max),
            ("size", pool_size),
        ] {
            write_metric_line(
                &mut out,
                "socrates_db_pool_connections",
                &["state"],
                &[label],
                value,
            );
        }

        write_scalar_gauge(
            &mut out,
            "socrates_live_replies_active",
            "Number of active streaming AI reply generations.",
            i64::try_from(state.live.active_count()).unwrap_or(i64::MAX),
        );
        write_scalar_gauge(
            &mut out,
            "socrates_voice_sessions_active",
            "Number of active realtime voice sessions.",
            i64::try_from(state.voice_sessions.active_count()).unwrap_or(i64::MAX),
        );

        let _ = writeln!(
            out,
            "# HELP socrates_service_up Current monitored service health status (1=healthy, 0=not healthy)."
        );
        let _ = writeln!(out, "# TYPE socrates_service_up gauge");
        for (service, healthy) in state.service_monitor.statuses() {
            write_metric_line(
                &mut out,
                "socrates_service_up",
                &["service"],
                &[service],
                i64::from(healthy),
            );
        }

        write_scalar_gauge(
            &mut out,
            "socrates_http_requests_in_flight",
            "Current number of in-flight HTTP requests (including open SSE streams).",
            self.http_requests_in_flight.load(Ordering::Relaxed),
        );
        self.http_requests_total.render(
            &mut out,
            "socrates_http_requests_total",
            "Total HTTP requests completed by method, route template, and status class.",
        );
        self.http_requests_aborted_total.render(
            &mut out,
            "socrates_http_requests_aborted_total",
            "Total HTTP requests aborted before response headers were sent by method and route template.",
        );
        self.http_request_errors_total.render(
            &mut out,
            "socrates_http_request_errors_total",
            "Total HTTP requests resulting in a structured API or SSE error code.",
        );
        self.http_request_timeouts_total.render(
            &mut out,
            "socrates_http_request_timeouts_total",
            "Total HTTP requests rejected by the request timeout middleware.",
        );
        self.http_request_duration_seconds.render(
            &mut out,
            "socrates_http_request_duration_seconds",
            "HTTP request latency distribution in seconds by method and route template.",
        );

        self.ai_requests_total.render(
            &mut out,
            "socrates_ai_requests_total",
            "Total AI provider calls by function and outcome.",
        );
        self.ai_retries_total.render(
            &mut out,
            "socrates_ai_retries_total",
            "Total AI provider retries by function.",
        );
        self.ai_request_duration_seconds.render(
            &mut out,
            "socrates_ai_request_duration_seconds",
            "AI provider call latency distribution in seconds by function.",
        );

        self.background_jobs_in_flight.render(
            &mut out,
            "socrates_background_jobs_in_flight",
            "Current number of in-flight background jobs by job type.",
        );
        self.background_jobs_total.render(
            &mut out,
            "socrates_background_jobs_total",
            "Total completed background jobs by job type and outcome.",
        );
        self.background_job_duration_seconds.render(
            &mut out,
            "socrates_background_job_duration_seconds",
            "Background job execution duration in seconds by job type.",
        );

        self.service_probes_total.render(
            &mut out,
            "socrates_service_probes_total",
            "Total monitored service health probes by service name and outcome.",
        );
        self.service_probe_duration_seconds.render(
            &mut out,
            "socrates_service_probe_duration_seconds",
            "Monitored service health probe latency in seconds by service name.",
        );
        self.translations_total.render(
            &mut out,
            "socrates_translations_total",
            "Total external translation requests by provider and outcome.",
        );
        self.translation_duration_seconds.render(
            &mut out,
            "socrates_translation_duration_seconds",
            "External translation request latency in seconds by provider.",
        );
        self.book_source_lookups_total.render(
            &mut out,
            "socrates_book_source_lookups_total",
            "Total external book source lookups by provider and outcome.",
        );
        self.complaint_mails_total.render(
            &mut out,
            "socrates_complaint_mails_total",
            "Total complaint notification emails processed by outcome.",
        );
        self.auth_events_total.render(
            &mut out,
            "socrates_auth_events_total",
            "Total authentication outcomes by method and outcome.",
        );
        self.diagnostic_writes_dropped_total.render(
            &mut out,
            "socrates_diagnostic_writes_dropped_total",
            "Total diagnostic writes dropped due to write backlog.",
        );
        self.trace_spans_dropped_total.render(
            &mut out,
            "socrates_trace_spans_dropped_total",
            "Total trace span batches dropped due to hourly cap or write backlog.",
        );
        self.error_fingerprints_dropped_total.render(
            &mut out,
            "socrates_error_fingerprints_dropped_total",
            "Total error fingerprint buckets dropped due to in-memory capacity limits.",
        );
        self.voice_service_requests_total.render(
            &mut out,
            "socrates_voice_service_requests_total",
            "Total realtime voice ASR/TTS node attempts by kind and outcome.",
        );
        self.voice_turn_failures_total.render(
            &mut out,
            "socrates_voice_turn_failures_total",
            "Total failed realtime voice turns by the reason code sent to the browser.",
        );
        self.voice_turn_funnel_total.render(
            &mut out,
            "socrates_voice_turn_funnel_total",
            "Total realtime voice utterances reaching each stage: speech_detected, too_short, asr_requested, empty_transcript, transcribed, delivered.",
        );

        out
    }

    #[doc(hidden)]
    pub fn render_recorded(&self) -> String {
        let mut out = String::new();
        write_scalar_gauge(
            &mut out,
            "socrates_http_requests_in_flight",
            "help",
            self.http_requests_in_flight.load(Ordering::Relaxed),
        );
        self.http_requests_total
            .render(&mut out, "socrates_http_requests_total", "help");
        self.http_requests_aborted_total.render(
            &mut out,
            "socrates_http_requests_aborted_total",
            "help",
        );
        self.http_request_duration_seconds.render(
            &mut out,
            "socrates_http_request_duration_seconds",
            "help",
        );
        self.translations_total
            .render(&mut out, "socrates_translations_total", "help");
        self.translation_duration_seconds.render(
            &mut out,
            "socrates_translation_duration_seconds",
            "help",
        );
        self.background_jobs_in_flight.render(
            &mut out,
            "socrates_background_jobs_in_flight",
            "help",
        );
        self.background_jobs_total
            .render(&mut out, "socrates_background_jobs_total", "help");
        self.background_job_duration_seconds.render(
            &mut out,
            "socrates_background_job_duration_seconds",
            "help",
        );
        self.service_probes_total
            .render(&mut out, "socrates_service_probes_total", "help");
        out
    }
}

fn status_class(status: u16) -> &'static str {
    match status {
        100..=199 => "1xx",
        200..=299 => "2xx",
        300..=399 => "3xx",
        400..=499 => "4xx",
        500..=599 => "5xx",
        _ => "other",
    }
}
