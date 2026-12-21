//! 容器健康檢查：`socrates-chat-backend healthcheck`。
//!
//! 映像是 distroless，沒有 shell 與 curl，所以由程式自己對本機的 `/ready` 送 GET。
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

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    /// 起一個只服務一次請求的假伺服器：路徑是 `/ready` 才回 `status_line`，否則回 404。
    async fn serve_once(status_line: &'static str) -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("bind test listener");
        let addr = listener.local_addr().expect("test listener address");
        tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut request = Vec::new();
            let mut chunk = [0u8; 256];
            while !request.ends_with(b"\r\n\r\n") {
                match socket.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
            }
            let response = if request.starts_with(b"GET /ready ") {
                format!("{status_line}Content-Length: 0\r\n\r\n")
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_owned()
            };
            let _ = socket.write_all(response.as_bytes()).await;
        });
        addr
    }

    #[test]
    fn target_uses_listen_port_and_loopback() {
        assert_eq!(
            target_from_listen_addr(Some("0.0.0.0:3456")),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 3456)
        );
        assert_eq!(
            target_from_listen_addr(Some("10.0.0.5:8080")),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080)
        );
    }

    #[test]
    fn target_falls_back_to_default_port() {
        let default = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_PORT);
        assert_eq!(target_from_listen_addr(None), default);
        assert_eq!(target_from_listen_addr(Some("not-an-address")), default);
    }

    #[tokio::test]
    async fn healthy_ready_endpoint_passes() {
        // 假伺服器只對 GET /ready 回 200，其他路徑回 404，所以通過即代表探測送的是 /ready
        let addr = serve_once("HTTP/1.1 200 OK\r\n").await;
        assert!(probe(addr).await);
    }

    #[tokio::test]
    async fn database_unavailable_fails() {
        let addr = serve_once("HTTP/1.1 503 Service Unavailable\r\n").await;
        assert!(!probe(addr).await);
    }

    #[tokio::test]
    async fn refused_connection_fails() {
        let addr = {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .expect("bind test listener");
            listener.local_addr().expect("test listener address")
        };
        assert!(!probe(addr).await);
    }

    #[test]
    fn parses_status_codes() {
        assert_eq!(parse_status(b"HTTP/1.1 200 OK\r\n"), Some(200));
        assert_eq!(
            parse_status(b"HTTP/1.0 503 Service Unavailable\r\n"),
            Some(503)
        );
        assert_eq!(parse_status(b"garbage"), None);
        assert_eq!(parse_status(b""), None);
    }
}
