use std::future::Future;

use axum::http::HeaderValue;
use rand::RngExt;
use tracing::Instrument;
use uuid::Uuid;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

pub const TRACEPARENT_HEADER: &str = "traceparent";
pub const REQUEST_ID_HEADER: &str = "x-request-id";

const ZERO_TRACE_ID: &str = "00000000000000000000000000000000";
const ZERO_SPAN_ID: &str = "0000000000000000";
const DEFAULT_TRACE_FLAGS: u8 = 0x01;

/// W3C Trace Context（版本 `00`）的執行期表示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceContext {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub trace_flags: u8,
}

impl TraceContext {
    /// 建立新的根追蹤上下文（沒有上游 `traceparent` 或格式無效時使用）。
    pub fn new_root() -> Self {
        Self {
            trace_id: generate_trace_id(),
            span_id: generate_span_id(),
            parent_span_id: None,
            trace_flags: DEFAULT_TRACE_FLAGS,
        }
    }

    /// 依 W3C Trace Context 規格解析上游 `traceparent`；缺少或格式無效時產生新的根追蹤。
    pub fn from_traceparent(raw: Option<&str>) -> Self {
        let Some(parsed) = raw.and_then(parse_traceparent) else {
            return Self::new_root();
        };
        Self {
            trace_id: parsed.trace_id,
            span_id: generate_span_id(),
            parent_span_id: Some(parsed.parent_id),
            trace_flags: parsed.trace_flags,
        }
    }

    pub fn child_span(&self) -> Self {
        Self {
            trace_id: self.trace_id.clone(),
            span_id: generate_span_id(),
            parent_span_id: Some(self.span_id.clone()),
            trace_flags: self.trace_flags,
        }
    }

    /// 序列化為標準 W3C `traceparent` 標頭值（`00-<trace_id>-<span_id>-<flags>`）。
    pub fn traceparent(&self) -> String {
        let mut buf = [0u8; 55];
        if self.write_traceparent_buf(&mut buf) {
            // SAFETY: buf only contains ASCII lowercase hex digits and '-'.
            return String::from_utf8(buf.to_vec()).unwrap_or_else(|_| {
                format!(
                    "00-{}-{}-{:02x}",
                    self.trace_id, self.span_id, self.trace_flags
                )
            });
        }
        format!(
            "00-{}-{}-{:02x}",
            self.trace_id, self.span_id, self.trace_flags
        )
    }

    /// 直接寫入 55-byte 堆疊緩衝區建立 `HeaderValue`，避免每請求額外配置 `String`。
    pub(crate) fn traceparent_header(&self) -> Option<HeaderValue> {
        let mut buf = [0u8; 55];
        if self.write_traceparent_buf(&mut buf) {
            return HeaderValue::from_bytes(&buf).ok();
        }
        HeaderValue::from_str(&self.traceparent()).ok()
    }

    fn write_traceparent_buf(&self, buf: &mut [u8; 55]) -> bool {
        let tid = self.trace_id.as_bytes();
        let sid = self.span_id.as_bytes();
        if tid.len() != 32 || sid.len() != 16 {
            return false;
        }
        buf[0] = b'0';
        buf[1] = b'0';
        buf[2] = b'-';
        buf[3..35].copy_from_slice(tid);
        buf[35] = b'-';
        buf[36..52].copy_from_slice(sid);
        buf[52] = b'-';
        buf[53] = HEX_LOWER[(self.trace_flags >> 4) as usize];
        buf[54] = HEX_LOWER[(self.trace_flags & 0x0f) as usize];
        true
    }
}

struct ParsedTraceparent {
    trace_id: String,
    parent_id: String,
    trace_flags: u8,
}

fn is_lower_hex(s: &str, expected_len: usize) -> bool {
    s.len() == expected_len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn parse_traceparent(raw: &str) -> Option<ParsedTraceparent> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split('-');
    let version = parts.next()?;
    let trace_id = parts.next()?;
    let parent_id = parts.next()?;
    let flags = parts.next()?;

    if !is_lower_hex(version, 2) || version == "ff" {
        return None;
    }
    // W3C Trace Context：version 00 必須剛好 4 段；未來版本（01..fe）允許尾端多出擴充段
    if version == "00" && parts.next().is_some() {
        return None;
    }
    if !is_lower_hex(trace_id, 32) || trace_id == ZERO_TRACE_ID {
        return None;
    }
    if !is_lower_hex(parent_id, 16) || parent_id == ZERO_SPAN_ID {
        return None;
    }
    if !is_lower_hex(flags, 2) {
        return None;
    }
    let trace_flags = u8::from_str_radix(flags, 16).ok()?;
    Some(ParsedTraceparent {
        trace_id: trace_id.to_owned(),
        parent_id: parent_id.to_owned(),
        trace_flags,
    })
}

#[inline]
fn encode_hex(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX_LOWER[(b >> 4) as usize]);
        out.push(HEX_LOWER[(b & 0x0f) as usize]);
    }
    String::from_utf8(out).unwrap_or_default()
}

/// 透過執行緒本地 ChaCha12 CSPRNG 產生 UUIDv4，避免每個 HTTP 請求呼叫 OS `getrandom`。
#[inline]
pub(crate) fn fast_uuid_v4() -> Uuid {
    let mut bytes: [u8; 16] = rand::rng().random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

#[inline]
pub(crate) fn fast_sample_roll() -> u8 {
    (rand::rng().random::<u32>() % 100) as u8
}

fn generate_trace_id() -> String {
    let mut rng = rand::rng();
    loop {
        let value: u128 = rng.random();
        if value != 0 {
            return encode_hex(&value.to_be_bytes());
        }
    }
}

fn generate_span_id() -> String {
    let mut rng = rand::rng();
    loop {
        let value: u64 = rng.random();
        if value != 0 {
            return encode_hex(&value.to_be_bytes());
        }
    }
}

tokio::task_local! {
    static TRACE_CONTEXT: TraceContext;
}

pub fn scope_trace<F: Future>(ctx: TraceContext, future: F) -> impl Future<Output = F::Output> {
    TRACE_CONTEXT.scope(ctx, future)
}

/// 取得目前的 `TraceContext`（不在請求或元件追蹤範圍內時為 `None`）。
pub fn current_trace() -> Option<TraceContext> {
    TRACE_CONTEXT.try_with(Clone::clone).ok()
}

pub fn current_traceparent() -> Option<String> {
    current_trace().map(|ctx| ctx.traceparent())
}

/// 讓 `tokio::spawn` 出去的背景工作同時繼承 `TraceContext`、`REQUEST_ID` 與目前 `tracing::Span`。
pub fn inherit_trace<F: Future>(future: F) -> impl Future<Output = F::Output> {
    // 先放到堆上：否則下面各個 `match` 分支會各自內嵌一份 `F`，在未最佳化的建置裡讓 future 大小倍增而撐爆堆疊。
    let future = Box::pin(future);
    let trace = current_trace();
    let request_id = crate::error::REQUEST_ID.try_with(Clone::clone).ok();
    let span = tracing::Span::current();
    async move {
        let with_req = async move {
            match request_id {
                Some(id) => crate::error::REQUEST_ID.scope(id, future).await,
                None => future.await,
            }
        };
        match trace {
            Some(ctx) => TRACE_CONTEXT.scope(ctx, with_req).await,
            None => with_req.await,
        }
    }
    .instrument(span)
}

/// 子 span 會帶上同一條 `trace_id`、`parent_span_id` 與新的 `span_id`，並保留外層請求的
/// `request_id` 與 `route`（若存在），確保內部日誌事件與既有監控欄位完全相容。
pub fn in_component_span<F: Future>(
    component: &'static str,
    operation: &'static str,
    future: F,
) -> impl Future<Output = F::Output> {
    in_component_span_with_target(component, operation, None::<&'static str>, future)
}

/// 同 [`in_component_span`]，另帶受控的目標識別名稱（例如監控服務名稱，**絕不可**傳入個資或原始 URL）。
pub fn in_component_span_with_target<'a, F: Future>(
    component: &'static str,
    operation: &'static str,
    target: Option<&'a str>,
    future: F,
) -> impl Future<Output = F::Output> + use<'a, F> {
    // 先放到堆上，避免巢狀包裝在未最佳化的建置裡把 future 大小層層疊加而撐爆堆疊。
    let future = Box::pin(future);
    async move {
        let child = current_trace()
            .map(|parent| parent.child_span())
            .unwrap_or_else(TraceContext::new_root);
        let request_id = crate::error::REQUEST_ID.try_with(Clone::clone).ok();
        let route = crate::observability::diagnostics::current_route();
        let span = tracing::info_span!(
            "component",
            component,
            operation,
            target,
            trace_id = %child.trace_id,
            span_id = %child.span_id,
            parent_span_id = child.parent_span_id.as_deref(),
            request_id = request_id.as_deref(),
            route = route.as_deref(),
        );
        let span_id = child.span_id.clone();
        let parent_span_id = child.parent_span_id.clone();
        let traced = scope_trace(child, future).instrument(span);
        crate::observability::trace_spans::timed(
            span_id,
            parent_span_id,
            component,
            operation,
            target.map(str::to_owned),
            traced,
        )
        .await
    }
}
