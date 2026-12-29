//! Search credentials are not chat providers. Build an isolated plan per lookup,
//! after the caller has established the teacher or classroom owner.
use crate::{
    AppState,
    ai::{
        providers::{self, KeyCheck},
        route::is_eligible,
    },
    books::web_search::{BookWebSearch, BraveBookSearch, SearchFallback},
    observability::diagnostics::Failure,
    system_ai::key_store,
    teacher_keys::{
        store::{self, KeyStatus, UsableKey},
        usage,
    },
};
use sqlx::PgPool;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use uuid::Uuid;

#[doc(hidden)]
pub const GOOGLE: &str = "google_books";
#[doc(hidden)]
pub const BRAVE: &str = "brave_search";

pub(crate) fn name(id: &str) -> Option<&'static str> {
    match id {
        GOOGLE => Some("Google Books"),
        BRAVE => Some("Brave Search"),
        _ => providers::find(id).map(|p| p.name),
    }
}

type WebSearch = (Arc<dyn BookWebSearch>, Option<Arc<dyn BookWebSearch>>);
type Rotation = HashMap<(Option<Uuid>, &'static str), Arc<AtomicUsize>>;
#[derive(Default)]
#[doc(hidden)]
pub struct Rotations(Mutex<Rotation>);

struct Slot {
    key: UsableKey,
    failed: AtomicBool,
}
struct Group {
    teacher: bool,
    slots: Vec<Arc<Slot>>,
    cursor: Arc<AtomicUsize>,
}
#[derive(Default)]
#[doc(hidden)]
pub struct Plan {
    groups: HashMap<&'static str, Vec<Group>>,
    /// Services with stored keys, including keys that are cooling down.
    configured: HashSet<&'static str>,
    pool: Option<PgPool>,
    classroom: Option<Uuid>,
}
tokio::task_local! { static SEARCH: Plan; }

impl Plan {
    pub(super) async fn load(
        state: &AppState,
        teacher: Option<Uuid>,
        classroom: Option<Uuid>,
    ) -> Self {
        let Some(cipher) = state.config.teacher_key_cipher.as_deref() else {
            return Self::default();
        };
        Self::resolve(
            &state.pool,
            cipher,
            &state.search_rotations,
            teacher,
            classroom,
        )
        .await
    }

    #[doc(hidden)]
    pub async fn resolve(
        pool: &PgPool,
        cipher: &crate::teacher_keys::crypto::KeyCipher,
        rotations: &Rotations,
        teacher: Option<Uuid>,
        classroom: Option<Uuid>,
    ) -> Self {
        let teacher = if let Some(id) = classroom {
            // The student or the author of the book is never the credential owner.
            sqlx::query_scalar::<_, Uuid>(
                "SELECT c.created_by FROM classrooms c
                 JOIN users u ON u.id=c.created_by JOIN teachers t ON t.email=u.email
                 WHERE c.id=$1 AND u.disabled_at IS NULL",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .unwrap_or_default()
        } else {
            teacher
        };
        let mut plan = Self {
            pool: Some(pool.clone()),
            classroom,
            ..Self::default()
        };
        let services = if classroom.is_none() && teacher.is_some() {
            &[GOOGLE][..]
        } else {
            &[GOOGLE, BRAVE][..]
        };
        for owner in teacher.into_iter().map(Some).chain([None]) {
            let result = match owner {
                Some(id) => store::keys_for_providers(pool, cipher, id, services).await,
                None => key_store::keys_for_providers(pool, cipher, services).await,
            };
            let Ok(mut all) = result else {
                tracing::warn!("search key lookup unavailable");
                continue;
            };
            for &service in services {
                let Some(keys) = all.remove(service) else {
                    continue;
                };
                if !keys.is_empty() {
                    plan.configured.insert(service);
                }
                let slots: Vec<_> = keys
                    .into_iter()
                    .filter(is_eligible)
                    .map(|key| {
                        Arc::new(Slot {
                            key,
                            failed: AtomicBool::new(false),
                        })
                    })
                    .collect();
                if slots.is_empty() {
                    continue;
                }
                let cursor = crate::mutex::lock(&rotations.0)
                    .entry((owner, service))
                    .or_default()
                    .clone();
                plan.groups.entry(service).or_default().push(Group {
                    teacher: owner.is_some(),
                    slots,
                    cursor,
                });
            }
        }
        plan
    }

    #[doc(hidden)]
    pub fn has(&self, service: &str) -> bool {
        self.groups.get(service).is_some_and(|groups| {
            groups
                .iter()
                .any(|g| g.slots.iter().any(|s| !s.failed.load(Ordering::Relaxed)))
        })
    }
    /// Web lookup backed by keys managed in the UI. Cooling keys still enable it:
    /// Brave then fails without a request and the OpenAI fallback takes over.
    pub(super) fn web_search(&self, config: &SearchFallback) -> Option<WebSearch> {
        if !config.enabled || !self.configured.contains(BRAVE) {
            return None;
        }
        Some((
            Arc::new(BraveBookSearch::new(String::new())),
            config.openai(),
        ))
    }
    #[doc(hidden)]
    pub fn web_search_with_fallback(
        &self,
        enabled: bool,
        openai: Option<(String, String)>,
    ) -> Option<WebSearch> {
        self.web_search(&SearchFallback {
            enabled,
            backup: None,
            openai,
        })
    }
    #[doc(hidden)]
    pub async fn run<F: Future>(self, f: F) -> F::Output {
        SEARCH.scope(self, f).await
    }
}

#[doc(hidden)]
pub fn available(service: &str) -> bool {
    SEARCH.try_with(|plan| plan.has(service)).unwrap_or(false)
}

#[doc(hidden)]
pub struct Attempt {
    slot: Arc<Slot>,
    teacher: bool,
    pool: PgPool,
    classroom: Option<Uuid>,
    service: &'static str,
}
impl Attempt {
    #[doc(hidden)]
    pub fn secret(&self) -> &str {
        self.slot.key.secret()
    }
    #[doc(hidden)]
    pub async fn finish(
        &self,
        operation: &str,
        status: Option<KeyStatus>,
        retry: Option<Duration>,
    ) {
        if status.is_some_and(|s| s != KeyStatus::Ok) {
            self.slot.failed.store(true, Ordering::Relaxed);
        }
        record(
            &self.pool,
            &self.slot.key,
            self.teacher,
            self.classroom,
            self.service,
            operation,
            (status, retry),
        )
        .await;
    }
}

// Only advance a tier's cursor when that tier is actually reached.
#[doc(hidden)]
pub fn attempts(service: &'static str, teacher: bool) -> Vec<Attempt> {
    SEARCH
        .try_with(|plan| {
            let pool = plan.pool.as_ref()?;
            let group = plan
                .groups
                .get(service)?
                .iter()
                .find(|g| g.teacher == teacher)?;
            let mut slots: Vec<_> = group
                .slots
                .iter()
                .filter(|s| !s.failed.load(Ordering::Relaxed))
                .cloned()
                .collect();
            if slots.is_empty() {
                return None;
            }
            let start = group.cursor.fetch_add(1, Ordering::Relaxed) % slots.len();
            slots.rotate_left(start);
            Some(
                slots
                    .into_iter()
                    .map(|slot| Attempt {
                        slot,
                        teacher,
                        pool: pool.clone(),
                        classroom: plan.classroom,
                        service,
                    })
                    .collect(),
            )
        })
        .ok()
        .flatten()
        .unwrap_or_default()
}

async fn record(
    pool: &PgPool,
    key: &UsableKey,
    teacher: bool,
    classroom: Option<Uuid>,
    service: &str,
    op: &str,
    (status, retry): (Option<KeyStatus>, Option<Duration>),
) {
    let result = if teacher {
        usage::record(pool, key.id, classroom, service, op, Some((0, 0))).await
    } else {
        key_store::record_usage(pool, key.id, service, op, Some((0, 0))).await
    };
    if let Err(e) = result {
        usage::log_record_failure(&e)
    }
    if let Some(status) = status.filter(|s| *s != KeyStatus::Ok || key.status != KeyStatus::Ok) {
        let result = if teacher {
            store::set_status_after(pool, key, status, retry).await
        } else {
            key_store::set_status_after(pool, key, status, retry).await
        };
        if result.is_err() {
            tracing::warn!("could not update search key status")
        }
    }
}

fn classify(service: &str, status: u16, bytes: &[u8]) -> Failure {
    if service == GOOGLE && matches!(status, 400 | 401 | 403) {
        return super::sources::classify_google_error(status, bytes);
    }
    let value = serde_json::from_slice::<serde_json::Value>(bytes).unwrap_or_default();
    match (
        status,
        value.pointer("/error/code").and_then(|s| s.as_str()),
    ) {
        (429, Some("QUOTA_LIMITED")) | (402, Some("CREDIT_EXHAUSTED" | "USAGE_LIMIT_EXCEEDED")) => {
            Failure::QuotaExceeded
        }
        (429, _) => Failure::RateLimited,
        (401 | 403, _) | (422, Some("INVALID_SUBSCRIPTION_TOKEN")) => Failure::InvalidKey,
        _ => Failure::ServiceError,
    }
}

type ResultBody = Result<serde_json::Value, (Option<u16>, Failure)>;

fn transport(err: reqwest::Error) -> (Option<u16>, Failure) {
    (
        None,
        if err.is_timeout() {
            Failure::Timeout
        } else {
            Failure::ConnectionFailed
        },
    )
}

async fn send(
    request: &reqwest::RequestBuilder,
    service: &str,
    key: &str,
) -> (ResultBody, Option<Duration>) {
    let Some(builder) = request.try_clone() else {
        return (Err((None, Failure::InvalidOutput)), None);
    };
    let header = if service == GOOGLE {
        "X-Goog-Api-Key"
    } else {
        "X-Subscription-Token"
    };
    let response = match builder.header(header, key).send().await {
        Ok(res) => res,
        Err(e) => return (Err(transport(e)), None),
    };
    let status = response.status();
    let retry = response
        .headers()
        .get("retry-after")
        .and_then(|r| r.to_str().ok())
        .and_then(|s| s.parse().ok())
        .map(Duration::from_secs);
    let result = if status.is_success() {
        super::http::read_json(response)
            .await
            .map_err(|err| (None, err.into_failure()))
    } else {
        let bytes = super::http::read_error_bytes(response).await;
        Err((
            Some(status.as_u16()),
            classify(service, status.as_u16(), &bytes),
        ))
    };
    (result, retry)
}

fn key_status(result: &ResultBody) -> Option<KeyStatus> {
    match result {
        Ok(_) => Some(KeyStatus::Ok),
        Err((_, Failure::QuotaExceeded)) => Some(KeyStatus::QuotaExhausted),
        Err((_, Failure::RateLimited)) => Some(KeyStatus::RateLimited),
        Err((_, Failure::InvalidKey)) => Some(KeyStatus::Invalid),
        _ => None,
    }
}

async fn timed_send(
    request: &reqwest::RequestBuilder,
    service: &'static str,
    operation: &'static str,
    key: &str,
) -> (ResultBody, Option<Duration>) {
    let timer = super::recommendations::trace::Timer::request(service, operation);
    let result = send(request, service, key).await;
    timer.finish(result.0.is_ok());
    result
}

#[doc(hidden)]
pub async fn lookup(
    request: reqwest::RequestBuilder,
    service: &'static str,
    operation: &'static str,
    env: Option<&str>,
    backup: Option<&str>,
) -> ResultBody {
    let mut last = Err((None, Failure::InvalidKey));
    for teacher in [true, false] {
        for attempt in attempts(service, teacher) {
            let (response, retry) =
                timed_send(&request, service, operation, attempt.secret()).await;
            let status = key_status(&response);
            attempt.finish(operation, status, retry).await;
            if response.is_ok() || status.is_none() {
                return response;
            }
            last = response;
        }
    }
    let Some(key) = env.filter(|k| !k.trim().is_empty()) else {
        return last;
    };
    let (response, _) = timed_send(&request, service, operation, key).await;
    if service == BRAVE
        && matches!(response, Err((_, Failure::QuotaExceeded)))
        && let Some(second) = backup
    {
        return timed_send(&request, service, operation, second).await.0;
    }
    response
}

pub(crate) async fn check(
    state: &AppState,
    teacher: bool,
    service: &str,
    key: &UsableKey,
) -> Result<KeyCheck, crate::error::ApiError> {
    if !matches!(service, GOOGLE | BRAVE) {
        let provider = providers::find(service).ok_or_else(crate::error::ApiError::not_found)?;
        return Ok(state.key_verifier.verify_key(provider, key.secret()).await);
    }
    let Ok(client) = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
    else {
        return Ok(KeyCheck::ConnectionFailed);
    };
    let url = if service == GOOGLE {
        "https://www.googleapis.com/books/v1/volumes?q=isbn:9780140449136&maxResults=1"
    } else {
        "https://api.search.brave.com/res/v1/web/search?q=ISBN+9780140449136&count=1"
    };
    let (response, retry) = send(&client.get(url), service, key.secret()).await;
    let response = response.and_then(|value| {
        let valid = if service == GOOGLE {
            value.get("totalItems").is_some_and(|n| n.is_u64()) || value["items"].is_array()
        } else {
            value["web"]["results"].is_array()
        };
        if valid && value.get("error").is_none() {
            Ok(value)
        } else {
            Err((None, Failure::InvalidOutput))
        }
    });
    let status = key_status(&response);
    record(
        &state.pool,
        key,
        teacher,
        None,
        service,
        "test",
        (status, retry),
    )
    .await;
    Ok(if response.is_ok() {
        KeyCheck::Usable
    } else {
        KeyCheck::ConnectionFailed
    })
}
