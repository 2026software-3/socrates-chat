use super::*;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// 讀取完整 HTTP 請求。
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

/// 建立只處理一次請求的本機 Mock Server。
async fn start_mock_server(status: &str, body: &str) -> (reqwest::Url, JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

    let address = listener.local_addr().unwrap();

    let endpoint = reqwest::Url::parse(&format!("http://{address}/v1/decisions")).unwrap();

    let response = format!(
        "HTTP/1.1 {}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n{}",
        status,
        body.len(),
        body,
    );

    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();

        let request = read_request(&mut stream).await;

        stream.write_all(response.as_bytes()).await.unwrap();

        stream.shutdown().await.unwrap();

        request
    });

    (endpoint, task)
}

/// 執行一次完整 HTTP 判斷。
async fn detect_with_response(status: &str, body: &str) -> Result<DetectionResult, DetectorError> {
    let (endpoint, server) = start_mock_server(status, body).await;

    let detector =
        OffTopicDetector::with_test_endpoint(DetectorConfig::default(), endpoint).unwrap();

    let result = detector
        .detect("Test topic", "Test question", "Test answer")
        .await;

    server.await.unwrap();

    result
}

/// 產生合法的 Decisions API 模擬回應。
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

#[tokio::test]
async fn test_http_off_topic() {
    let result = detect_with_response("200 OK", &decision_body(0.95))
        .await
        .unwrap();

    assert_eq!(result.probability, 0.95);
    assert!(result.is_off_topic);
}

#[tokio::test]
async fn test_http_on_topic() {
    let result = detect_with_response("200 OK", &decision_body(0.05))
        .await
        .unwrap();

    assert_eq!(result.probability, 0.05);
    assert!(!result.is_off_topic);
}

#[tokio::test]
async fn test_http_threshold_boundary() {
    let result = detect_with_response("200 OK", &decision_body(0.30))
        .await
        .unwrap();

    assert!(result.is_off_topic);
}

#[tokio::test]
async fn test_http_invalid_json() {
    let result = detect_with_response("200 OK", "invalid JSON").await;

    assert!(matches!(result, Err(DetectorError::InvalidResponse)));
}

#[tokio::test]
async fn test_http_missing_decision() {
    let result = detect_with_response("200 OK", r#"{"answers":[]}"#).await;

    assert!(matches!(result, Err(DetectorError::MissingDecision)));
}

#[tokio::test]
async fn test_http_invalid_probability() {
    let result = detect_with_response("200 OK", &decision_body(1.5)).await;

    assert!(matches!(result, Err(DetectorError::InvalidProbability(_))));
}

#[tokio::test]
async fn test_http_unauthorized() {
    let result = detect_with_response("401 Unauthorized", "{}").await;

    assert!(matches!(result, Err(DetectorError::Unauthorized)));
}

#[tokio::test]
async fn test_http_forbidden() {
    let result = detect_with_response("403 Forbidden", "{}").await;

    assert!(matches!(result, Err(DetectorError::Forbidden)));
}

#[tokio::test]
async fn test_http_rate_limited() {
    let result = detect_with_response(
        "429 Too Many Requests",
        r#"{"error":{"code":"rate_limit_exceeded"}}"#,
    )
    .await;

    assert!(matches!(result, Err(DetectorError::RateLimited)));
}

#[tokio::test]
async fn test_http_quota_exceeded() {
    let result = detect_with_response(
        "429 Too Many Requests",
        r#"{"error":{"code":"insufficient_quota"}}"#,
    )
    .await;

    assert!(matches!(result, Err(DetectorError::QuotaExceeded)));
}

#[tokio::test]
async fn test_http_internal_server_error() {
    let result = detect_with_response("500 Internal Server Error", "{}").await;

    assert!(matches!(result, Err(DetectorError::ServerError(500))));
}

#[tokio::test]
async fn test_http_service_unavailable() {
    let result = detect_with_response("503 Service Unavailable", "{}").await;

    assert!(matches!(result, Err(DetectorError::ServerError(503))));
}

#[tokio::test]
async fn test_http_request_content() {
    let (endpoint, server) = start_mock_server("200 OK", &decision_body(0.95)).await;

    let config = DetectorConfig::default();

    let expected_model = config.model.clone();
    let expected_instructions = config.instructions.clone();

    let detector = OffTopicDetector::with_test_endpoint(config, endpoint).unwrap();

    detector
        .detect("Topic", "Question", "Answer")
        .await
        .unwrap();

    let request = server.await.unwrap();

    let header_end = request
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap();

    let headers = String::from_utf8_lossy(&request[..header_end]);

    assert!(headers.starts_with("POST /v1/decisions HTTP/1.1"));

    assert!(
        headers
            .lines()
            .any(|line| { line.eq_ignore_ascii_case("authorization: Bearer test-key") })
    );

    let body: serde_json::Value = serde_json::from_slice(&request[header_end + 4..]).unwrap();

    assert_eq!(body["model"], expected_model);

    assert_eq!(body["input"][0]["role"], "user");

    assert_eq!(body["input"][0]["content"][0]["type"], "input_json");

    let data = &body["input"][0]["content"][0]["data"];

    assert_eq!(data["topic"], "Topic");
    assert_eq!(data["question"], "Question");
    assert_eq!(data["answer"], "Answer");

    assert_eq!(body["questions"][0]["type"], "predicate");

    assert_eq!(body["questions"][0]["name"], "off_topic");

    assert_eq!(body["questions"][0]["instructions"], expected_instructions);
}
