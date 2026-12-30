//! 容器健康檢查：`socrates-chat-backend healthcheck`。
//!
//! 對本機的 `/ready` 送 GET。
//! 只看狀態碼是否為 2xx，不讀回應內容。

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

const DEFAULT_PORT: u16 = 3000;
/// 比 `/ready` 自己的資料庫逾時（3 秒）稍長，避免探測先逾時而誤判。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// 狀態行（例如 `HTTP/1.1 200 OK\r\n`）只需要讀到這個長度。
const STATUS_LINE_LIMIT: usize = 64;

/// 由 `LISTEN_ADDR` 推出本機要連的位址：埠沿用設定，主機一律用迴路位址（設定可能是 `0.0.0.0`）。
/// 未設定或無法解析時用預設埠。
pub fn target_from_listen_addr(listen: Option<&str>) -> SocketAddr {
    let port = listen
        .and_then(|value| value.parse::<SocketAddr>().ok())
        .map_or(DEFAULT_PORT, |addr| addr.port());
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

/// 對 `target` 送 `GET /ready`；回應 2xx 才算健康。連不上、逾時或回應無法解析都算不健康。
pub async fn probe(target: SocketAddr) -> bool {
    timeout(PROBE_TIMEOUT, probe_once(target))
        .await
        .unwrap_or(false)
}

async fn probe_once(target: SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect(target).await else {
        return false;
    };
    let request = format!("GET /ready HTTP/1.1\r\nHost: {target}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).await.is_err() {
        return false;
    }
    let mut status_line = Vec::with_capacity(STATUS_LINE_LIMIT);
    let mut byte = [0u8; 1];
    while status_line.len() < STATUS_LINE_LIMIT {
        match stream.read(&mut byte).await {
            Ok(1) => {
                status_line.push(byte[0]);
                if status_line.ends_with(b"\r\n") {
                    break;
                }
            }
            _ => break,
        }
    }
    parse_status(&status_line).is_some_and(|code| (200..300).contains(&code))
}

fn parse_status(status_line: &[u8]) -> Option<u16> {
    std::str::from_utf8(status_line)
        .ok()?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}
