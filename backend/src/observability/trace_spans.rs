//! Span 儲存與慢請求查詢（F-42.2、S-09.3「追蹤與錯誤事件」）。
//!
//! 每個請求在入口建立一個 [`Collector`]；專案的 span 輔助函式（`telemetry::in_component_span` 系列）
//! 結束時把耗時記進去。請求結束時才決定要不要保存（tail-based）：回應 5xx、請求內發生過失敗的診斷事件、
//! 耗時達門檻，或隨機取樣。只存白名單屬性，不存請求或回應內容、SQL、URL 查詢字串、使用者識別或錯誤原文。
//!
//! 寫入在背景進行，有同時寫入上限與每小時保存上限；資料庫吃緊或超過上限時直接丟棄，不影響原請求。
//! 只有請求處理期間建立的 span 會被收錄；回應開始後才執行的工作（例如 SSE 串流本體）不在其中。

mod capture;
mod http;

pub(crate) use capture::{
    AsyncTraceAnchor, finish_with_anchor, inherit_span_collector, note_failure, purge_expired,
    scope_anchor, timed,
};
pub use capture::{
    CaptureConfig, DEFAULT_SAMPLE_PERCENT, DEFAULT_SLOW_MS, MAX_SPANS_PER_TRACE,
    MAX_STORED_TRACES_PER_HOUR, flush,
};
#[doc(hidden)]
pub use capture::{
    Collector, HourlyCap, Row, SpanRecord, is_ignored_route, rows_for, scope, should_keep,
};
pub use http::routes;
pub(crate) use http::{__path_detail, __path_list};
