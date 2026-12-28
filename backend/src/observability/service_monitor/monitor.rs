use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::{DateTime, TimeDelta, Utc};
use futures_util::future::join_all;
use reqwest::{Client, Url};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use tokio::sync::Mutex;
use utoipa::ToSchema;

use crate::{AppState, READY_DB_TIMEOUT, mutex::lock, observability::timed_db};

use super::config::{DATABASE, MonitoredService, ServiceText, endpoint_target};

const HISTORY_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) const RETENTION_DAYS: i64 = 30;
const RECENT_EVENTS: usize = 10;
const MAX_PENDING_EVENTS: usize = 100;

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Checking,
    NoData,
    Healthy,
    Unhealthy,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum ServiceFailure {
    ConnectionFailed,
    Timeout,
    #[serde(rename = "non_2xx")]
    #[sqlx(rename = "non_2xx")]
    Non2xx,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum EventStatus {
    Healthy,
    Unhealthy,
}

#[doc(hidden)]
#[derive(Clone, FromRow, Serialize, ToSchema)]
pub struct StatusEvent {
    #[serde(skip)]
    pub service_name: String,
    pub status: EventStatus,
    pub occurred_at: DateTime<Utc>,
    pub failure: Option<ServiceFailure>,
}

#[doc(hidden)]
#[derive(Clone, Default, Serialize, ToSchema)]
pub struct CurrentStatus {
    pub status: Status,
    pub failure: Option<ServiceFailure>,
    response_time_ms: Option<u64>,
    checked_at: Option<DateTime<Utc>>,
    last_healthy_at: Option<DateTime<Utc>>,
    pub status_since: Option<DateTime<Utc>>,
}

#[doc(hidden)]
#[derive(Default)]
pub struct ProbeState {
    pub current: CurrentStatus,
    consecutive_failures: u8,
    first_failure_at: Option<DateTime<Utc>>,
}

#[doc(hidden)]
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Trigger {
    Scheduled,
    Manual,
}

#[doc(hidden)]
pub struct ProbeResult {
    pub failure: Option<ServiceFailure>,
    pub response_time_ms: Option<u64>,
}

impl ProbeState {
    #[doc(hidden)]
    pub fn observe(&mut self, result: ProbeResult, at: DateTime<Utc>, trigger: Trigger) {
        self.current.checked_at = Some(at);
        self.current.response_time_ms = result.response_time_ms;
        let next = if result.failure.is_none() {
            self.consecutive_failures = 0;
            self.first_failure_at = None;
            self.current.last_healthy_at = Some(at);
            Status::Healthy
        } else if trigger == Trigger::Manual {
            return;
        } else {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            self.first_failure_at.get_or_insert(at);
            match (self.current.status, self.consecutive_failures) {
                (_, 2..) => Status::Unhealthy,
                (Status::Checking, _) => Status::NoData,
                (status, _) => status,
            }
        };
        if next != self.current.status {
            self.current.status = next;
            self.current.status_since = Some(match next {
                Status::Unhealthy => self.first_failure_at.unwrap_or(at),
                _ => at,
            });
        }
        self.current.failure = result.failure.filter(|_| next == Status::Unhealthy);
    }

    #[doc(hidden)]
    pub fn event(&self, name: &str) -> Option<StatusEvent> {
        let status = match self.current.status {
            Status::Healthy if self.consecutive_failures == 0 => EventStatus::Healthy,
            Status::Unhealthy => EventStatus::Unhealthy,
            Status::Checking | Status::NoData | Status::Healthy => return None,
        };
        Some(StatusEvent {
            service_name: name.to_string(),
            status,
            occurred_at: self.current.status_since?,
            failure: self.current.failure,
        })
    }
}

pub(super) struct Service {
    pub(super) name: String,
    label: ServiceText,
    impact: ServiceText,
    endpoint: Option<Url>,
    target: Option<String>,
    pub(super) state: std::sync::Mutex<ProbeState>,
    pub(super) last_manual: std::sync::Mutex<Option<Instant>>,
    pub(super) in_flight: Mutex<()>,
    pub(super) outbox: std::sync::Mutex<Vec<StatusEvent>>,
}

impl Service {
    fn new(
        name: String,
        label: ServiceText,
        impact: ServiceText,
        endpoint: Option<Url>,
        target: Option<String>,
    ) -> Self {
        Self {
            name,
            label,
            impact,
            endpoint,
            target,
            state: std::sync::Mutex::default(),
            last_manual: std::sync::Mutex::default(),
            in_flight: Mutex::default(),
            outbox: std::sync::Mutex::default(),
        }
    }

    pub(super) fn view(&self) -> ServiceView {
        ServiceView {
            name: self.name.clone(),
            label: self.label.clone(),
            impact: self.impact.clone(),
            target: self.target.clone(),
            current: lock(&self.state).current.clone(),
            recent_events: vec![],
            availability: None,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ServiceView {
    pub(super) name: String,
    label: ServiceText,
    impact: ServiceText,
    pub(super) target: Option<String>,
    #[serde(flatten)]
    pub(super) current: CurrentStatus,
    /// Healthy time divided by known time (0–1), null when no known interval exists.
    availability: Option<f64>,
    recent_events: Vec<StatusEvent>,
}

/// 周邊服務的狀態摘要（不含資料庫）。
#[doc(hidden)]
#[derive(Default, Serialize, ToSchema)]
pub struct ServiceSummary {
    pub total: u32,
    pub healthy: u32,
    pub unhealthy: u32,
    /// 檢查中或尚無資料
    pub unknown: u32,
}

pub(super) struct Rows {
    pub(super) views: Vec<ServiceView>,
    pub(super) history_available: bool,
}

#[doc(hidden)]
pub struct Monitor {
    http: Client,
    pub(super) services: Vec<Service>,
    voice: std::sync::Mutex<Vec<Arc<Service>>>,
    metrics: Arc<crate::observability::metrics::Metrics>,
}

impl Monitor {
    #[doc(hidden)]
    pub fn new(config: &[MonitoredService]) -> Self {
        Self::with_metrics(config, Arc::default())
    }

    #[doc(hidden)]
    pub fn with_metrics(
        config: &[MonitoredService],
        metrics: Arc<crate::observability::metrics::Metrics>,
    ) -> Self {
        let database = Service::new(
            DATABASE.into(),
            ServiceText::Text("PostgreSQL".into()),
            ServiceText::Translations(BTreeMap::from([
                ("zh-TW".into(), "全站".into()),
                ("en".into(), "Entire site".into()),
                ("es".into(), "Todo el sitio".into()),
            ])),
            None,
            None,
        );
        let services = std::iter::once(database)
            .chain(config.iter().map(|item| {
                Service::new(
                    item.name.clone(),
                    item.label.clone(),
                    item.impact.clone(),
                    Some(item.endpoint.clone()),
                    Some(item.target()),
                )
            }))
            .collect();
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(READY_DB_TIMEOUT)
            .build()
            .expect("failed to construct service probe HTTP client");
        Self {
            http,
            services,
            voice: std::sync::Mutex::default(),
            metrics,
        }
    }

    async fn probe(&self, service: &Service, pool: &PgPool) -> ProbeResult {
        crate::observability::telemetry::in_component_span_with_target(
            "service_probe",
            "health_check",
            Some(&service.name),
            async {
                let start = Instant::now();
                let elapsed_ms = || u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                let result = if let Some(url) = &service.endpoint {
                    let mut req = self.http.get(url.clone());
                    // 只透傳 W3C traceparent，不帶 cookie 或授權標頭。
                    if let Some(tp) = crate::observability::telemetry::current_traceparent() {
                        req = req.header(crate::observability::telemetry::TRACEPARENT_HEADER, tp);
                    }
                    match req.send().await {
                        Ok(response) => ProbeResult {
                            failure: (!response.status().is_success())
                                .then_some(ServiceFailure::Non2xx),
                            response_time_ms: Some(elapsed_ms()),
                        },
                        Err(error) if error.is_timeout() => ProbeResult {
                            failure: Some(ServiceFailure::Timeout),
                            response_time_ms: None,
                        },
                        Err(_) => ProbeResult {
                            failure: Some(ServiceFailure::ConnectionFailed),
                            response_time_ms: None,
                        },
                    }
                } else {
                    match crate::probe_database(pool).await {
                        Ok(Ok(_)) => ProbeResult {
                            failure: None,
                            response_time_ms: Some(elapsed_ms()),
                        },
                        Err(_) | Ok(Err(sqlx::Error::PoolTimedOut)) => ProbeResult {
                            failure: Some(ServiceFailure::Timeout),
                            response_time_ms: None,
                        },
                        Ok(Err(_)) => ProbeResult {
                            failure: Some(ServiceFailure::ConnectionFailed),
                            response_time_ms: None,
                        },
                    }
                };
                let outcome = match result.failure {
                    None => "ok",
                    Some(ServiceFailure::ConnectionFailed) => "connection_failed",
                    Some(ServiceFailure::Timeout) => "timeout",
                    Some(ServiceFailure::Non2xx) => "non_2xx",
                };
                self.metrics
                    .record_service_probe(&service.name, outcome, start.elapsed());
                result
            },
        )
        .await
    }

    pub(super) async fn check(&self, service: &Service, pool: &PgPool, trigger: Trigger) -> bool {
        let result = self.probe(service, pool).await;
        let ok = result.failure.is_none();
        let pending = {
            let mut state = lock(&service.state);
            state.observe(result, Utc::now(), trigger);
            let mut outbox = lock(&service.outbox);
            if let Some(event) = state.event(&service.name)
                && outbox.last().is_none_or(|last| last.status != event.status)
            {
                if outbox.len() >= MAX_PENDING_EVENTS {
                    outbox.remove(0);
                }
                outbox.push(event);
            }
            outbox.clone()
        };
        let mut written = 0;
        for event in pending {
            match tokio::time::timeout(HISTORY_TIMEOUT, record_event(pool, event)).await {
                Ok(Ok(())) => written += 1,
                Ok(Err(error)) => {
                    tracing::warn!(
                        service = %service.name,
                        class = %crate::error::db_error_class(&error),
                        "service status event write failed"
                    );
                    break;
                }
                Err(_) => {
                    tracing::warn!(
                        service = %service.name,
                        "service status event write timed out"
                    );
                    break;
                }
            }
        }
        lock(&service.outbox).drain(..written);
        ok
    }

    #[doc(hidden)]
    pub async fn check_at(&self, index: usize, pool: &PgPool, trigger: Trigger) -> bool {
        self.check(&self.services[index], pool, trigger).await
    }

    #[doc(hidden)]
    pub fn service_current_at(&self, index: usize) -> CurrentStatus {
        self.services[index].view().current
    }

    #[doc(hidden)]
    pub fn service_outbox_empty_at(&self, index: usize) -> bool {
        lock(&self.services[index].outbox).is_empty()
    }

    #[doc(hidden)]
    pub async fn service_rows_status(
        &self,
        pool: &PgPool,
        period_days: i64,
    ) -> (bool, Vec<Status>) {
        let rows = self.service_rows(pool, period_days).await;
        (
            rows.history_available,
            rows.views.into_iter().map(|v| v.current.status).collect(),
        )
    }

    #[doc(hidden)]
    pub fn retain_non_database(&mut self) {
        self.services.retain(|s| s.name != DATABASE);
    }

    #[doc(hidden)]
    pub fn observe_voice_service(
        &self,
        service_name: &str,
        result: ProbeResult,
        at: DateTime<Utc>,
        trigger: Trigger,
    ) {
        let voice = self.voice_services();
        let target = voice
            .iter()
            .find(|s| s.name == service_name)
            .expect("voice service exists");
        lock(&target.state).observe(result, at, trigger);
    }

    #[doc(hidden)]
    pub fn summary(&self) -> ServiceSummary {
        let voice = self.voice_services();
        let voice_targets: Vec<&str> = voice
            .iter()
            .filter_map(|service| service.target.as_deref())
            .collect();
        let mut summary = ServiceSummary::default();
        for service in self
            .services
            .iter()
            .filter(|s| {
                s.name != DATABASE
                    && s.target
                        .as_deref()
                        .is_none_or(|target| !voice_targets.contains(&target))
            })
            .chain(voice.iter().map(|service| &**service))
        {
            summary.total += 1;
            match lock(&service.state).current.status {
                Status::Healthy => summary.healthy += 1,
                Status::Unhealthy => summary.unhealthy += 1,
                Status::Checking | Status::NoData => summary.unknown += 1,
            }
        }
        summary
    }

    pub(crate) fn statuses(&self) -> Vec<(String, bool)> {
        let voice = self.voice_services();
        self.services
            .iter()
            .chain(voice.iter().map(|service| &**service))
            .map(|service| {
                (
                    service.name.clone(),
                    lock(&service.state).current.status == Status::Healthy,
                )
            })
            .collect()
    }

    pub(super) async fn service_rows(&self, pool: &PgPool, period_days: i64) -> Rows {
        let services: Vec<_> = self.services.iter().collect();
        rows(&services, pool, period_days).await
    }

    /// 讓即時語音節點（S-19 的 cascade 節點）與語音服務節點（S-19.1 的 ASR／TTS）各有一個監控項目。
    #[doc(hidden)]
    pub fn sync_voice(
        &self,
        nodes: &[crate::voice::nodes::Node],
        service_nodes: &[crate::voice::service_nodes::ServiceNode],
        insecure_node_http: bool,
    ) {
        let realtime = ServiceText::Translations(BTreeMap::from([
            ("zh-TW".into(), "即時語音".into()),
            ("en".into(), "Real-time voice".into()),
            ("es".into(), "Voz en tiempo real".into()),
        ]));
        let speech_input = ServiceText::Translations(BTreeMap::from([
            ("zh-TW".into(), "語音輸入".into()),
            ("en".into(), "Voice input".into()),
            ("es".into(), "Entrada de voz".into()),
        ]));
        let speech_output = ServiceText::Translations(BTreeMap::from([
            ("zh-TW".into(), "語音回覆".into()),
            ("en".into(), "Voice replies".into()),
            ("es".into(), "Respuestas de voz".into()),
        ]));
        let mut wanted: Vec<(String, String, Url, ServiceText)> = nodes
            .iter()
            .filter_map(|node| {
                let endpoint = crate::voice::nodes::health_url(&node.realtime_url)?;
                Some((
                    voice_service_name(node.id),
                    node.name.clone(),
                    endpoint,
                    realtime.clone(),
                ))
            })
            .collect();
        wanted.extend(service_nodes.iter().filter_map(|node| {
            let endpoint =
                crate::voice::service_nodes::health_url(node.kind, &node.url, insecure_node_http)?;
            let impact = match node.kind {
                crate::voice::service_nodes::Kind::Asr => speech_input.clone(),
                crate::voice::service_nodes::Kind::Tts => speech_output.clone(),
                crate::voice::service_nodes::Kind::Session => realtime.clone(),
            };
            Some((
                voice_service_node_name(node.kind, node.id),
                node.name.clone(),
                endpoint,
                impact,
            ))
        }));
        let mut voice = lock(&self.voice);
        voice.retain(|service| {
            wanted.iter().any(|(name, label, endpoint, _)| {
                *name == service.name
                    && service.endpoint.as_ref() == Some(endpoint)
                    && matches!(&service.label, ServiceText::Text(text) if text == label)
            })
        });
        for (name, label, endpoint, impact) in wanted {
            if voice.iter().all(|service| service.name != name) {
                let target = endpoint_target(&endpoint);
                voice.push(Arc::new(Service::new(
                    name,
                    ServiceText::Text(label),
                    impact,
                    Some(endpoint),
                    Some(target),
                )));
            }
        }
    }

    pub(super) fn voice_services(&self) -> Vec<Arc<Service>> {
        lock(&self.voice).clone()
    }

    pub(super) async fn voice_views(
        &self,
        pool: &PgPool,
        period_days: i64,
    ) -> HashMap<String, ServiceView> {
        let owned = self.voice_services();
        let services: Vec<_> = owned.iter().map(|service| &**service).collect();
        rows(&services, pool, period_days)
            .await
            .views
            .into_iter()
            .map(|view| (view.name.clone(), view))
            .collect()
    }
}

#[doc(hidden)]
pub fn voice_service_name(id: crate::voice::nodes::NodeId) -> String {
    format!("voice-node:{id}")
}

pub(crate) fn voice_service_node_name(
    kind: crate::voice::service_nodes::Kind,
    id: crate::voice::nodes::NodeId,
) -> String {
    format!("voice-service:{}:{id}", kind.as_str())
}

async fn rows(services: &[&Service], pool: &PgPool, period_days: i64) -> Rows {
    let now = Utc::now();
    let names: Vec<_> = services
        .iter()
        .map(|service| service.name.as_str())
        .collect();
    let mut history = timed_db(
        HISTORY_TIMEOUT,
        "service status history read",
        load_history(pool, &names, now),
    )
    .await;
    let mut views: Vec<_> = services
        .iter()
        .map(|service| {
            let mut row = service.view();
            if let Some(events) = history
                .as_mut()
                .and_then(|history| history.remove(&service.name))
            {
                row.availability = availability(&events, now - TimeDelta::days(period_days), now);
                row.recent_events = events.into_iter().rev().take(RECENT_EVENTS).collect();
            }
            row
        })
        .collect();
    views.sort_by_key(|service| service.current.status != Status::Unhealthy);
    Rows {
        views,
        history_available: history.is_some(),
    }
}

#[doc(hidden)]
pub async fn run_scheduled_cycle(state: &AppState) {
    crate::observability::telemetry::in_component_span(
        "background_job",
        "service_monitor_cycle",
        async {
            let job_metric = state.metrics.track_background_job("service_monitor");
            let monitor = &state.service_monitor;
            monitor.sync_voice(
                &state.voice_nodes.all(state).await,
                &state.voice_service_nodes.all(&state.pool).await,
                state.voice_service_nodes.insecure_node_http(),
            );
            let voice = monitor.voice_services();
            let all = monitor
                .services
                .iter()
                .chain(voice.iter().map(|service| &**service));
            let results = join_all(all.map(|service| async {
                if let Ok(_guard) = service.in_flight.try_lock() {
                    monitor
                        .check(service, &state.pool, Trigger::Scheduled)
                        .await
                } else {
                    true
                }
            }))
            .await;
            let all_ok = results.into_iter().all(std::convert::identity);
            job_metric.finish(if all_ok { "ok" } else { "degraded" });
        },
    )
    .await;
}

pub fn spawn(state: &AppState) {
    let state = state.clone();
    let probe_interval = state.config.service_probe_interval;
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(probe_interval);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            run_scheduled_cycle(&state).await;
        }
    });
}

#[doc(hidden)]
pub async fn record_event(pool: &PgPool, event: StatusEvent) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    // Serialize the read/insert across processes. The text prefix namespaces the advisory lock.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('service-status:' || $1, 0))")
        .bind(&event.service_name)
        .execute(&mut *tx)
        .await?;
    let latest: Option<(EventStatus, DateTime<Utc>)> = sqlx::query_as(
        "SELECT status, occurred_at FROM service_status_events
         WHERE service_name = $1
         ORDER BY occurred_at DESC, id DESC LIMIT 1",
    )
    .bind(&event.service_name)
    .fetch_optional(&mut *tx)
    .await?;
    if latest.is_none_or(|(status, at)| status != event.status && at <= event.occurred_at) {
        sqlx::query("INSERT INTO service_status_events (service_name, status, occurred_at, failure) VALUES ($1, $2, $3, $4)")
            .bind(event.service_name).bind(event.status).bind(event.occurred_at).bind(event.failure)
            .execute(&mut *tx).await?;
    }
    tx.commit().await
}

#[doc(hidden)]
pub async fn load_history(
    pool: &PgPool,
    names: &[&str],
    now: DateTime<Utc>,
) -> Result<BTreeMap<String, Vec<StatusEvent>>, sqlx::Error> {
    let rows: Vec<StatusEvent> = sqlx::query_as(
        "SELECT service_name, status, occurred_at, failure FROM service_status_events
         WHERE service_name = ANY($1) AND occurred_at >= $2 AND occurred_at <= $3
         ORDER BY occurred_at, id",
    )
    .bind(names)
    .bind(now - TimeDelta::days(RETENTION_DAYS))
    .bind(now)
    .fetch_all(pool)
    .await?;
    let mut by_service = BTreeMap::<_, Vec<_>>::new();
    for row in rows {
        by_service
            .entry(row.service_name.clone())
            .or_default()
            .push(row);
    }
    Ok(by_service)
}

#[doc(hidden)]
pub fn availability(events: &[StatusEvent], from: DateTime<Utc>, to: DateTime<Utc>) -> Option<f64> {
    let mut known = 0;
    let mut healthy = 0;
    for (index, event) in events.iter().enumerate() {
        let end = events.get(index + 1).map_or(to, |next| next.occurred_at);
        let duration = (end - event.occurred_at.max(from))
            .num_microseconds()
            .unwrap_or(0)
            .max(0);
        known += duration;
        if event.status == EventStatus::Healthy {
            healthy += duration;
        }
    }
    (known > 0).then_some(healthy as f64 / known as f64)
}
