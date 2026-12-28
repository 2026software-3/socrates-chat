//! 擷取日誌的共用工具，讓同一個測試執行檔裡可以有多個測試各自擷取。
//!
//! 全域 subscriber 整個程序只能設定一次，所以只由這裡安裝，測試不要自己呼叫 `init()`。
//! 需要時在該執行檔的 `main.rs` 宣告 `#[path = "../common/logs.rs"] mod logs;`；
//! 不放進 `common/mod.rs`，因為 fuzzing 也會編譯那個檔案，但沒有 `tracing-subscriber`。

#![allow(dead_code)]

use std::{
    io,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use tracing::{Dispatch, dispatcher::DefaultGuard};
use tracing_subscriber::{
    Layer, filter::dynamic_filter_fn, fmt::MakeWriter, layer::SubscriberExt,
    util::SubscriberInitExt,
};

#[derive(Clone, Default)]
pub struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    pub fn text(&self) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

static KEEP_PROCESS_LOGS: AtomicBool = AtomicBool::new(false);

/// 安裝全域 subscriber。預設不輸出，但會讓每個 callsite 保持可用：沒有它的話，其他測試的執行緒
/// 可能先把 callsite 記成「沒有人要」，`capture` 就收不到（同 `logging.rs` 單元測試的處理）。
#[expect(
    clippy::disallowed_methods,
    reason = "整合測試程序唯一的全域 subscriber"
)]
fn process_logs() -> &'static Captured {
    static LOGS: OnceLock<Captured> = OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = Captured::default();
        let layer = tracing_subscriber::fmt::layer()
            .with_writer(logs.clone())
            .with_ansi(false)
            // tungstenite 在 TRACE 會印出收送的整個訊息（含語音），測試自己的 WebSocket 用戶端也一樣，
            // 分不出是不是被測程式寫的，所以不收
            .with_filter(dynamic_filter_fn(|metadata, _| {
                KEEP_PROCESS_LOGS.load(Ordering::Relaxed)
                    && !metadata.target().starts_with("tungstenite")
            }));
        tracing_subscriber::registry().with(layer).init();
        logs
    })
}

/// 只擷取這個測試的日誌，直到 guard 被丟棄。`#[sqlx::test]` 與 `#[tokio::test]` 用單執行緒 runtime，
/// 測試與它 spawn 的 task 都在同一個執行緒，所以收得到，也不會混入並行的其他測試。
pub fn capture<S: Into<Dispatch>>(
    subscriber: impl FnOnce(Captured) -> S,
) -> (Captured, DefaultGuard) {
    process_logs();
    let logs = Captured::default();
    let guard = tracing::dispatcher::set_default(&subscriber(logs.clone()).into());
    (logs, guard)
}

/// 擷取整個程序的日誌（TRACE 等級、任何執行緒，`tungstenite` 除外），包含並行的其他測試：要找的內容必須是這個測試獨有的。
/// 正在使用 [`capture`] 的測試不會寫到這裡。
pub fn capture_process() -> &'static Captured {
    let logs = process_logs();
    KEEP_PROCESS_LOGS.store(true, Ordering::Relaxed);
    logs
}
