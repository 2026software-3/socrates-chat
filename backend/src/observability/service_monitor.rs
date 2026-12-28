mod config;
mod http;
mod monitor;

#[doc(hidden)]
pub const PROBE_TIMEOUT: std::time::Duration = crate::READY_DB_TIMEOUT;
#[doc(hidden)]
pub use config::DATABASE;
pub use config::{DEFAULT_PROBE_INTERVAL, MonitoredService, parse_probe_interval};
pub(crate) use http::{__path_check, __path_list, routes};
pub use monitor::spawn;
#[doc(hidden)]
pub use monitor::{
    CurrentStatus, EventStatus, Monitor, ProbeResult, ProbeState, ServiceFailure, ServiceSummary,
    Status, StatusEvent, Trigger, availability, load_history, record_event, run_scheduled_cycle,
    voice_service_name,
};
