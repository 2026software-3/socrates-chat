use super::*;

use crate::off_topic::provider::OffTopicInput;
use crate::off_topic::service::{DetectionOutcome, OffTopicService};

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::timeout;

const TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// 讀取完整的 HTTP 請求。
async fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let mut request = Vec::new();
    let mut buffer = [0u8; 4096];

    loop {
        let size = stream.read(&mut buffer).await.unwrap();

        assert!(size > 0, "HTTP request ended early");

        request.extend_from_slice(&buffer[..size]);

        assert!(request.len() <= 1024 * 1024, "HTTP request too large");

        let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
            continue;
        };

        let headers = String::from_utf8_lossy(&request[..header_end]);

        let content_length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;

                if name.eq_ignore_ascii_case("content-length") {
                    Some(value.trim().parse::<usize>().unwrap())
                } else {
                    None
                }
            })
            .unwrap_or(0);

        if request.len() >= header_end + 4 + content_length {
            return request;
        }
    }
}

/// 建立 HTTP 回應。
fn http_response(status: &str, extra_headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         {}\r\n{}",
        status,
        body.len(),
        extra_headers,
        body,
    )
}

/// 建立一次性 Mock Server。
async fn start_server(response: String) -> (reqwest::Url, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

    let address = listener.local_addr().unwrap();

    let endpoint = reqwest::Url::parse(&format!("http://{address}/v1/decisions")).unwrap();

    let task = tokio::spawn(async move {
        timeout(TEST_TIMEOUT, async {
            let (mut stream, _) = listener.accept().await.unwrap();

            read_request(&mut stream).await;

            stream.write_all(response.as_bytes()).await.unwrap();

            stream.shutdown().await.unwrap();
        })
        .await
        .expect("Mock server timed out");
    });

    (endpoint, task)
}

/// 產生合法的判斷結果。
fn decision_body(probability: f64) -> String {
    serde_json::json!({
        "answers": [
            {
                "type": "predicate",
                "name": "off_topic",
                "probability": probability
            }
        ]
    })
    .to_string()
}

// ========================================
// 1. API 請求逾時
// ========================================

#[tokio::test]
async fn test_http_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

    let address = listener.local_addr().unwrap();

    let endpoint = reqwest::Url::parse(&format!("http://{address}/v1/decisions")).unwrap();

    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();

        read_request(&mut stream).await;

        // 故意不回傳 HTTP Response。
        std::future::pending::<()>().await;
    });

    let config = DetectorConfig {
        timeout: Duration::from_millis(500),
        ..DetectorConfig::default()
    };

    let detector = OffTopicDetector::with_test_endpoint(config, endpoint).unwrap();

    let result = timeout(TEST_TIMEOUT, detector.detect("Topic", "Question", "Answer")).await;

    server.abort();
    let _ = server.await;

    assert!(matches!(result.unwrap(), Err(DetectorError::Timeout)));
}

// ========================================
// 2. 網路連線失敗
// ========================================

#[tokio::test]
async fn test_connection_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

    let address = listener.local_addr().unwrap();

    // 關閉 Listener，模擬無法連線。
    drop(listener);

    let endpoint = reqwest::Url::parse(&format!("http://{address}/v1/decisions")).unwrap();

    let config = DetectorConfig {
        timeout: Duration::from_secs(10),
        ..DetectorConfig::default()
    };

    let detector = OffTopicDetector::with_test_endpoint(config, endpoint).unwrap();

    let result = detector.detect("Topic", "Question", "Answer").await;

    assert!(
        matches!(&result, Err(DetectorError::ConnectionError)),
        "Expected ConnectionError, but received: {:?}",
        result
    );
}

// ========================================
// 3. 過大的 HTTP 429 錯誤回應
// ========================================

#[tokio::test]
async fn test_oversized_error_body() {
    let body = serde_json::json!({
        "error": {
            "code": "insufficient_quota",
            "message": "x".repeat(70 * 1024)
        }
    })
    .to_string();

    assert!(body.len() > MAX_ERROR_BODY_BYTES);

    let response = http_response("429 Too Many Requests", "", &body);

    let (endpoint, server) = start_server(response).await;

    let detector =
        OffTopicDetector::with_test_endpoint(DetectorConfig::default(), endpoint).unwrap();

    let result = detector.detect("Topic", "Question", "Answer").await;

    // Client 可能因大小限制提前關閉連線。
    // 因此這裡不要求 Server 必須完成全部寫入。
    let _ = server.await;

    assert!(matches!(result, Err(DetectorError::RateLimited)));
}

// ========================================
// 4. 禁止 HTTP 重新導向
// ========================================

#[tokio::test]
async fn test_redirect_not_followed() {
    let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

    let target_address = target_listener.local_addr().unwrap();

    let location = format!("Location: http://{target_address}/redirected\r\n");

    let response = http_response("302 Found", &location, "");

    let (endpoint, server) = start_server(response).await;

    let detector =
        OffTopicDetector::with_test_endpoint(DetectorConfig::default(), endpoint).unwrap();

    let result = detector.detect("Topic", "Question", "Answer").await;

    server.await.unwrap();

    assert!(matches!(result, Err(DetectorError::HttpStatus(302))));
}

// ========================================
// 5. Service 的 HTTP 異常處理
// ========================================

#[tokio::test]
async fn test_service_http_failure() {
    let response = http_response("503 Service Unavailable", "", "{}");

    let (endpoint, server) = start_server(response).await;

    let detector =
        OffTopicDetector::with_test_endpoint(DetectorConfig::default(), endpoint).unwrap();

    let service = OffTopicService::new(Arc::new(detector));

    let input = OffTopicInput::new("Topic", "Question", "Answer");

    let outcome = service.evaluate(&input).await;

    server.await.unwrap();

    assert!(matches!(
        &outcome,
        DetectionOutcome::Unavailable(DetectorError::ServerError(503))
    ));

    assert!(!outcome.is_checked());
    assert_eq!(outcome.is_off_topic(), None);
}

// ========================================
// 6. 多個請求同時執行
// ========================================

#[tokio::test]
async fn test_concurrent_requests() {
    const REQUEST_COUNT: usize = 20;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

    let address = listener.local_addr().unwrap();

    let endpoint = reqwest::Url::parse(&format!("http://{address}/v1/decisions")).unwrap();

    let server = tokio::spawn(async move {
        timeout(TEST_TIMEOUT, async {
            let mut handlers = Vec::new();

            for _ in 0..REQUEST_COUNT {
                let (mut stream, _) = listener.accept().await.unwrap();

                handlers.push(tokio::spawn(async move {
                    let request = read_request(&mut stream).await;

                    let header_end = request
                        .windows(4)
                        .position(|window| window == b"\r\n\r\n")
                        .unwrap();

                    let body: serde_json::Value =
                        serde_json::from_slice(&request[header_end + 4..]).unwrap();

                    let answer = body["input"][0]["content"][0]["data"]["answer"]
                        .as_str()
                        .unwrap();

                    let id = answer.parse::<usize>().unwrap();

                    let probability = if id % 2 == 0 { 0.95 } else { 0.05 };

                    let response = http_response("200 OK", "", &decision_body(probability));

                    stream.write_all(response.as_bytes()).await.unwrap();

                    stream.shutdown().await.unwrap();
                }));
            }

            for handler in handlers {
                handler.await.unwrap();
            }
        })
        .await
        .expect("Concurrent server timed out");
    });

    let detector = Arc::new(
        OffTopicDetector::with_test_endpoint(DetectorConfig::default(), endpoint).unwrap(),
    );

    let mut tasks = Vec::new();

    for id in 0..REQUEST_COUNT {
        let detector = detector.clone();

        tasks.push(tokio::spawn(async move {
            let result = detector
                .detect("Topic", "Question", &id.to_string())
                .await
                .unwrap();

            (id, result)
        }));
    }

    let mut off_topic_count = 0;
    let mut on_topic_count = 0;

    for task in tasks {
        let (id, result) = timeout(TEST_TIMEOUT, task).await.unwrap().unwrap();

        assert_eq!(result.is_off_topic, id % 2 == 0);

        if result.is_off_topic {
            off_topic_count += 1;
            assert_eq!(result.probability, 0.95);
        } else {
            on_topic_count += 1;
            assert_eq!(result.probability, 0.05);
        }
    }

    server.await.unwrap();

    assert_eq!(off_topic_count, 10);
    assert_eq!(on_topic_count, 10);
}

// ========================================
// 7. 正常與異常請求同時執行
// ========================================

#[tokio::test]
async fn test_concurrent_success_and_failure() {
    let success_response = http_response("200 OK", "", &decision_body(0.95));

    let failure_response = http_response("500 Internal Server Error", "", "{}");

    let (success_endpoint, success_server) = start_server(success_response).await;

    let (failure_endpoint, failure_server) = start_server(failure_response).await;

    let success_service = OffTopicService::new(Arc::new(
        OffTopicDetector::with_test_endpoint(DetectorConfig::default(), success_endpoint).unwrap(),
    ));

    let failure_service = OffTopicService::new(Arc::new(
        OffTopicDetector::with_test_endpoint(DetectorConfig::default(), failure_endpoint).unwrap(),
    ));

    let input = OffTopicInput::new("Topic", "Question", "Answer");

    let (success, failure) = tokio::join!(
        success_service.evaluate(&input),
        failure_service.evaluate(&input)
    );

    success_server.await.unwrap();
    failure_server.await.unwrap();

    assert_eq!(success.is_off_topic(), Some(true));

    assert!(matches!(
        &failure,
        DetectionOutcome::Unavailable(DetectorError::ServerError(500))
    ));

    assert_eq!(failure.is_off_topic(), None);
}
