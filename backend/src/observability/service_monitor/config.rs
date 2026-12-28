use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    time::Duration,
};

use reqwest::Url;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::config::ConfigError;

pub(super) const DATABASE: &str = "database";
pub const DEFAULT_PROBE_INTERVAL: Duration = Duration::from_secs(30);
const MIN_PROBE_INTERVAL_SECS: u64 = 10;
const MAX_PROBE_INTERVAL_SECS: u64 = 300;

#[derive(Clone, Debug, Deserialize, Serialize, ToSchema)]
#[serde(untagged)]
pub(super) enum ServiceText {
    Text(String),
    Translations(BTreeMap<String, String>),
}

impl ServiceText {
    fn has_text(&self) -> bool {
        match self {
            Self::Text(text) => !text.trim().is_empty(),
            Self::Translations(map) => {
                !map.is_empty() && map.values().all(|text| !text.trim().is_empty())
            }
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitoredService {
    pub(super) name: String,
    pub(super) label: ServiceText,
    pub(super) impact: ServiceText,
    #[serde(rename = "url")]
    pub(super) endpoint: Url,
}

impl fmt::Debug for MonitoredService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MonitoredService")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl MonitoredService {
    pub fn parse(input: &str) -> Result<Vec<Self>, ConfigError> {
        if input.trim().is_empty() {
            return Ok(Vec::new());
        }
        let entries: Vec<serde_json::Value> = serde_json::from_str(input)
            .map_err(|_| ConfigError("MONITORED_SERVICES must be a JSON array".into()))?;
        let mut names = HashSet::from([DATABASE.to_string()]);
        entries
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                let error =
                    |field| ConfigError(format!("invalid MONITORED_SERVICES[{index}].{field}"));
                let mut service: Self = serde_json::from_value(value).map_err(|_| {
                    ConfigError(format!(
                        "invalid MONITORED_SERVICES[{index}] (expected name, label, url and impact)"
                    ))
                })?;
                if service.name.is_empty()
                    || !service
                        .name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    || !names.insert(service.name.clone())
                {
                    return Err(error("name (invalid, duplicate or reserved)"));
                }
                if !service.label.has_text() {
                    return Err(error("label"));
                }
                if !service.impact.has_text() {
                    return Err(error("impact"));
                }
                let url = &mut service.endpoint;
                if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
                    return Err(error("url (expected an HTTP(S) URL)"));
                }
                // reqwest interprets URL userinfo as Basic auth. Remove it before constructing a request.
                url.set_password(None).map_err(|()| error("url"))?;
                url.set_username("").map_err(|()| error("url"))?;
                url.set_fragment(None);
                Ok(service)
            })
            .collect()
    }

    pub(super) fn target(&self) -> String {
        endpoint_target(&self.endpoint)
    }
}

pub(super) fn endpoint_target(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}{}", url.path()),
        None => format!("{host}{}", url.path()),
    }
}

/// 解析 `SERVICE_PROBE_INTERVAL_SECS`：未設定或空白用預設 30 秒；
/// 不是整數或不在 10 至 300 秒內時回錯誤，讓啟動失敗而不是悄悄改用別的值。
pub fn parse_probe_interval(raw: Option<&str>) -> Result<Duration, ConfigError> {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return Ok(DEFAULT_PROBE_INTERVAL);
    };
    raw.parse::<u64>()
        .ok()
        .filter(|secs| (MIN_PROBE_INTERVAL_SECS..=MAX_PROBE_INTERVAL_SECS).contains(secs))
        .map(Duration::from_secs)
        .ok_or_else(|| {
            ConfigError(format!(
                "SERVICE_PROBE_INTERVAL_SECS must be a whole number of seconds between \
                 {MIN_PROBE_INTERVAL_SECS} and {MAX_PROBE_INTERVAL_SECS}"
            ))
        })
}
