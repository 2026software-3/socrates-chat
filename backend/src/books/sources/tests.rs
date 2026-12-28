use super::{cache, *};
use crate::observability::logging::Captured;
use axum::{Router, http::StatusCode, routing::get};
use serde_json::{Value, json};

async fn mock_server(
    google_status: StatusCode,
    google_body: String,
    ol_status: StatusCode,
    ol_body: String,
    hang_google: bool,
) -> (String, tokio::task::JoinHandle<()>) {
    let app = Router::new()
        .route(
            "/volumes",
            get(move || {
                let body = google_body.clone();
                async move {
                    if hang_google {
                        std::future::pending::<()>().await;
                    }
                    (google_status, body)
                }
            }),
        )
        .route(
            "/search.json",
            get(move || {
                let body = ol_body.clone();
                async move { (ol_status, body) }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, handle)
}

#[tokio::test]
async fn classifies_google_books_and_open_library_failures() {
    let cases = [
        (
            StatusCode::FORBIDDEN,
            json!({"error":{"code":403,"message":"Permission denied on the service.","details":[{"reason":"ACCESS_DENIED"}]}}).to_string(),
            BookSourceError::http(BookProvider::GoogleBooks, 403, Failure::InvalidKey),
        ),
        (
            StatusCode::FORBIDDEN,
            json!({"error":{"code":403,"message":"Daily Limit Exceeded","errors":[{"reason":"dailyLimitExceeded"}]}}).to_string(),
            BookSourceError::http(BookProvider::GoogleBooks, 403, Failure::QuotaExceeded),
        ),
        (
            StatusCode::BAD_REQUEST,
            json!({"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","details":[{"reason":"API_KEY_INVALID"}]}}).to_string(),
            BookSourceError::http(BookProvider::GoogleBooks, 400, Failure::InvalidKey),
        ),
        (
            StatusCode::TOO_MANY_REQUESTS,
            json!({"error":{"code":429,"message":"Too many requests"}}).to_string(),
            BookSourceError::http(BookProvider::GoogleBooks, 429, Failure::RateLimited),
        ),
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "upstream error".to_owned(),
            BookSourceError::http(BookProvider::GoogleBooks, 500, Failure::ServiceError),
        ),
        (
            StatusCode::OK,
            "{not-json".to_owned(),
            BookSourceError::new(BookProvider::GoogleBooks, Failure::InvalidOutput),
        ),
    ];

    for (status, body, expected) in cases {
        let (url, server) = mock_server(
            status,
            body,
            StatusCode::OK,
            json!({"docs":[]}).to_string(),
            false,
        )
        .await;
        let src = HttpBookSource::with_urls(
            Some("synthetic-key".into()),
            format!("{url}/volumes"),
            format!("{url}/search.json"),
        );
        let err = src.search("ethics").await.unwrap_err();
        assert_eq!(err, expected);
        server.abort();
    }

    let (url, server) = mock_server(
        StatusCode::OK,
        "{}".to_owned(),
        StatusCode::OK,
        "{}".to_owned(),
        true,
    )
    .await;
    let src = HttpBookSource::with_urls(
        Some("synthetic-key".into()),
        format!("{url}/volumes"),
        format!("{url}/search.json"),
    )
    // flaky-ok: Google 假服務永遠不回應（pending），逾時必定先於回應發生；機器慢也只會更晚失敗，結果不變
    .with_provider_timeout(Duration::from_millis(50));
    let err = src.search("ethics").await.unwrap_err();
    assert_eq!(
        err,
        BookSourceError::new(BookProvider::GoogleBooks, Failure::Timeout)
    );
    server.abort();

    let (url, server) = mock_server(
        StatusCode::OK,
        "{}".to_owned(),
        StatusCode::SERVICE_UNAVAILABLE,
        "unavailable".to_owned(),
        false,
    )
    .await;
    let src =
        HttpBookSource::with_urls(None, format!("{url}/volumes"), format!("{url}/search.json"));
    let err = src.search("ethics").await.unwrap_err();
    assert_eq!(
        err,
        BookSourceError::http(BookProvider::OpenLibrary, 503, Failure::ServiceError)
    );
    server.abort();
}

#[tokio::test]
async fn warn_logs_omit_api_key_query_and_upstream_body() {
    let captured = Captured::default();
    let subscriber = crate::observability::logging::json_subscriber()
        .with_env_filter(crate::observability::logging::env_filter(Some("warn")))
        .with_writer(captured.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let (url, server) = mock_server(
        StatusCode::FORBIDDEN,
        json!({"error":{"code":403,"message":"secret-body-marker"}}).to_string(),
        StatusCode::OK,
        "{}".to_owned(),
        false,
    )
    .await;
    let src = HttpBookSource::with_urls(
        Some("AIza-synthetic-secret-key".into()),
        format!("{url}/volumes"),
        format!("{url}/search.json"),
    );
    let err = src.search("secret-query-text").await.unwrap_err();
    assert_eq!(
        err,
        BookSourceError::http(BookProvider::GoogleBooks, 403, Failure::InvalidKey)
    );
    server.abort();

    let logs = captured.text();
    assert!(logs.contains("google_books"), "{logs}");
    assert!(logs.contains("invalid_key"), "{logs}");
    assert!(logs.contains("403"), "{logs}");
    assert!(!logs.contains("AIza-synthetic-secret-key"), "{logs}");
    assert!(!logs.contains("secret-query-text"), "{logs}");
    assert!(!logs.contains("secret-body-marker"), "{logs}");
}

#[tokio::test]
async fn share_equivalent_searches_only_within_a_generation() {
    let first = with_volume_cache(None, async {
        let a = cache::search_cell("Book  Title");
        let b = cache::search_cell("book title");
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(
            &cache::search_cell("正義"),
            &cache::search_cell("正义")
        ));
        assert!(!Arc::ptr_eq(&cache::search_cell("Book: Guide"), &a));
        assert!(a.get_or_try_init(|| async { Err(()) }).await.is_err());
        assert!(b.get().is_none());
        a
    })
    .await;
    with_volume_cache(None, async {
        assert!(!Arc::ptr_eq(&first, &cache::search_cell("book title")));
    })
    .await;
}

#[tokio::test]
async fn concurrent_queries_share_only_successful_details_within_one_run() {
    let first = with_volume_cache(None, async {
        let a = cache::volume_cell("a");
        let b = cache::volume_cell("a");
        assert!(!Arc::ptr_eq(&a, &cache::volume_cell("b")));
        assert!(a.get_or_try_init(|| async { Err(()) }).await.is_err());
        let (x, y) = tokio::join!(
            a.get_or_init(|| async { Value::from(1) }),
            b.get_or_init(|| async { Value::from(2) })
        );
        assert_eq!(x, y);
        a
    })
    .await;
    with_volume_cache(None, async {
        assert!(!Arc::ptr_eq(&first, &cache::volume_cell("a")));
    })
    .await;
}
