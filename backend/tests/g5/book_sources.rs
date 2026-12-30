use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use serde_json::{Value, json};
use socrates_chat_backend::books::sources::{BookSource, HttpBookSource};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

async fn server(google_status: StatusCode, google: Value, ol: Value) -> (String, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let volumes = google.clone();
    let app = Router::new()
        .route(
            "/volumes/{id}",
            get(
                move |axum::extract::Path(id): axum::extract::Path<String>| {
                    let detail = volumes["items"]
                        .as_array()
                        .and_then(|items| items.iter().find(|item| item["id"] == id))
                        .cloned()
                        .unwrap_or(Value::Null);
                    async move { Json(detail) }
                },
            ),
        )
        .route(
            "/volumes",
            get(move |headers: HeaderMap| {
                let body = google.clone();
                async move {
                    assert_eq!(headers.get("x-goog-api-key").unwrap(), "synthetic-test-key");
                    (google_status, Json(body))
                }
            }),
        )
        .route(
            "/search.json",
            get(move || {
                let body = ol.clone();
                let calls = counted.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Json(body)
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, calls)
}

#[tokio::test]
async fn usable_google_book_does_not_call_fallback() {
    let (url,calls)=server(StatusCode::OK,json!({"items":[{"id":"synthetic-volume","volumeInfo":{"title":"Synthetic ethics","authors":["Synthetic Author"],"publishedDate":"2025-02-01","language":"en","industryIdentifiers":[{"type":"ISBN_13","identifier":"9780140449334"}]}}]}),json!({"docs":[]})).await;
    let provider = HttpBookSource::with_urls(
        Some("synthetic-test-key".into()),
        format!("{url}/volumes"),
        format!("{url}/search.json"),
    );
    let books = provider.search("Synthetic ethics").await.unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].source, "Google Books");
    assert_eq!(books[0].publication_year.as_deref(), Some("2025"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

async fn detailed_server(
    google_status: StatusCode,
    google_body: String,
    ol_status: StatusCode,
    ol_body: Value,
    edition: Value,
) -> (String, Arc<AtomicUsize>, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let google_calls = Arc::new(AtomicUsize::new(0));
    let ol_calls = Arc::new(AtomicUsize::new(0));
    let edition_calls = Arc::new(AtomicUsize::new(0));
    let g = google_calls.clone();
    let o = ol_calls.clone();
    let e = edition_calls.clone();
    let volumes: Value = serde_json::from_str(&google_body).unwrap_or(Value::Null);
    let app = Router::new()
        .route(
            "/volumes/{id}",
            get(
                move |axum::extract::Path(id): axum::extract::Path<String>, headers: HeaderMap| {
                    assert_eq!(headers.get("x-goog-api-key").unwrap(), "synthetic-test-key");
                    let detail = volumes
                        .get("items")
                        .and_then(Value::as_array)
                        .and_then(|items| items.iter().find(|item| item["id"] == id))
                        .cloned()
                        .unwrap_or(Value::Null);
                    async { Json(detail) }
                },
            ),
        )
        .route(
            "/volumes",
            get(move |headers: HeaderMap| {
                let body = google_body.clone();
                let calls = g.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(headers.get("x-goog-api-key").unwrap(), "synthetic-test-key");
                    (google_status, body)
                }
            }),
        )
        .route(
            "/search.json",
            get(move |headers: HeaderMap| {
                let body = ol_body.clone();
                let calls = o.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    assert!(headers.get("x-goog-api-key").is_none());
                    (ol_status, Json(body))
                }
            }),
        )
        .route(
            "/books/{edition}",
            get(move |headers: HeaderMap| {
                let body = edition.clone();
                let calls = e.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    assert!(headers.get("x-goog-api-key").is_none());
                    Json(body)
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, google_calls, ol_calls, edition_calls)
}
fn provider(url: &str, key: bool) -> HttpBookSource {
    HttpBookSource::with_urls(
        key.then(|| "synthetic-test-key".into()),
        format!("{url}/volumes"),
        format!("{url}/search.json"),
    )
}
fn ol_result() -> Value {
    json!({"docs":[{"key":"/works/OL42W","title":"Synthetic ethics","author_name":["WORK author must not become edition author"],"isbn":["9780140449334"],"language":["spa"],"first_publish_year":1900,"editions":{"docs":[{"key":"/books/OL42M"}]}}]})
}
fn edition_result() -> Value {
    json!({"key":"/books/OL42M","title":"Synthetic ethics","publish_date":"2024","isbn_13":["9780306406157"],"languages":[{"key":"/languages/eng"}],"description":{"value":"Synthetic edition description"}})
}

#[tokio::test]
async fn zero_unrelated_or_unidentifiable_google_candidates_use_verified_ol_edition() {
    for google in [
        json!({"totalItems":0}),
        json!({"items":[{"id":"other-volume","volumeInfo":{"title":"Synthetic gardening"}}]}),
        json!({"items":[{"volumeInfo":{"title":"Synthetic ethics"}}]}),
    ] {
        let (url, g, o, e) = detailed_server(
            StatusCode::OK,
            google.to_string(),
            StatusCode::OK,
            ol_result(),
            edition_result(),
        )
        .await;
        let rows = provider(&url, true)
            .search("Synthetic ethics")
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.source, "Open Library");
        assert_eq!(row.source_id, "/books/OL42M");
        assert_eq!(row.language.as_deref(), Some("eng"));
        assert_eq!(row.publication_year.as_deref(), Some("2024"));
        assert_eq!(row.isbn.as_deref(), Some("9780306406157"));
        assert!(row.authors.is_none());
        assert_eq!(g.load(Ordering::SeqCst), 1);
        assert_eq!(o.load(Ordering::SeqCst), 1);
        assert_eq!(e.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn google_errors_and_malformed_payloads_do_not_trigger_fallback() {
    for (status, body) in [
        (
            StatusCode::TOO_MANY_REQUESTS,
            json!({"error":"synthetic quota failure"}).to_string(),
        ),
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "synthetic internal failure".into(),
        ),
        (StatusCode::OK, "not-json".into()),
        (StatusCode::OK, json!({"items":{}}).to_string()),
        (StatusCode::OK, json!({}).to_string()),
        (StatusCode::OK, json!({"error":{"code":403}}).to_string()),
    ] {
        let (url, g, o, e) =
            detailed_server(status, body, StatusCode::OK, ol_result(), edition_result()).await;
        assert!(
            provider(&url, true)
                .search("Synthetic ethics")
                .await
                .is_err()
        );
        assert_eq!(g.load(Ordering::SeqCst), 1);
        assert_eq!(o.load(Ordering::SeqCst), 0);
        assert_eq!(e.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn missing_key_uses_openlibrary_and_failure_is_not_empty_success() {
    let (url, g, o, _) = detailed_server(
        StatusCode::OK,
        json!({"totalItems":0}).to_string(),
        StatusCode::SERVICE_UNAVAILABLE,
        json!({}),
        json!({}),
    )
    .await;
    assert!(
        provider(&url, false)
            .search("Synthetic ethics")
            .await
            .is_err()
    );
    assert_eq!(g.load(Ordering::SeqCst), 0);
    assert_eq!(o.load(Ordering::SeqCst), 1);
    assert!(
        provider(&url, true)
            .search("Synthetic ethics")
            .await
            .is_err()
    );
    assert_eq!(g.load(Ordering::SeqCst), 1);
    assert_eq!(o.load(Ordering::SeqCst), 2);
    let (url, _, o, _) = detailed_server(
        StatusCode::OK,
        json!({"totalItems":0}).to_string(),
        StatusCode::OK,
        json!({"docs":{}}),
        json!({}),
    )
    .await;
    assert!(
        provider(&url, true)
            .search("Synthetic ethics")
            .await
            .is_err()
    );
    assert_eq!(o.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn both_sources_empty_is_normal_and_isbn_queries_verify_requested_version() {
    let (url, _, o, _) = detailed_server(
        StatusCode::OK,
        json!({"totalItems":0}).to_string(),
        StatusCode::OK,
        json!({"docs":[]}),
        json!({}),
    )
    .await;
    assert!(
        provider(&url, true)
            .search("Synthetic ethics")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(o.load(Ordering::SeqCst), 1);
    let google = json!({"items":[{"id":"synthetic-isbn","volumeInfo":{"title":"Synthetic ethics","industryIdentifiers":[{"type":"ISBN_10","identifier":"0306406152"}]}}]});
    let (url, _, o, _) = detailed_server(
        StatusCode::OK,
        google.to_string(),
        StatusCode::OK,
        json!({"docs":[]}),
        json!({}),
    )
    .await;
    assert_eq!(
        provider(&url, true)
            .search("978-0-306-40615-7")
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(o.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn malformed_or_mismatched_ol_edition_ids_are_not_verified_candidates() {
    let mut result = ol_result();
    result["docs"][0]["editions"]["docs"][0]["key"] = json!("/books/OLM");
    let (url, _, _, e) = detailed_server(
        StatusCode::OK,
        json!({"totalItems":0}).to_string(),
        StatusCode::OK,
        result,
        edition_result(),
    )
    .await;
    assert!(
        provider(&url, true)
            .search("Synthetic ethics")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        e.load(Ordering::SeqCst),
        0,
        "a malformed edition ID must not be fetched"
    );
    let mut wrong = edition_result();
    wrong["key"] = json!("/books/OL99M");
    let (url, _, _, _) = detailed_server(
        StatusCode::OK,
        json!({"totalItems":0}).to_string(),
        StatusCode::OK,
        ol_result(),
        wrong,
    )
    .await;
    assert!(
        provider(&url, true)
            .search("Synthetic ethics")
            .await
            .unwrap()
            .is_empty(),
        "a different returned edition must not be relabelled as the requested one"
    );
}

async fn delayed_server(
    google_delay: std::time::Duration,
    ol_delay: std::time::Duration,
) -> (String, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let app = Router::new()
        .route(
            "/volumes",
            get(move || async move {
                tokio::time::sleep(google_delay).await;
                Json(json!({"totalItems":0}))
            }),
        )
        .route(
            "/search.json",
            get(move || {
                let calls = counted.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(ol_delay).await;
                    Json(json!({"docs":[]}))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, calls)
}

#[tokio::test]
async fn google_timeout_is_failure_and_does_not_start_openlibrary() {
    use std::time::Duration;
    let (url, calls) = delayed_server(Duration::from_millis(200), Duration::ZERO).await;
    let result = provider(&url, true)
        // flaky-ok: Google 假服務延遲 200ms，遠大於 40ms 預算，預算必定先到期；機器慢時兩者同樣延後，結果不變
        .with_provider_timeout(Duration::from_millis(40))
        .search("Synthetic ethics")
        .await;
    assert!(result.is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn openlibrary_budget_includes_search_edition_verification_and_courtesy_wait() {
    use std::time::Duration;
    let (url, _, calls, editions) = detailed_server(
        StatusCode::OK,
        json!({"totalItems":0}).to_string(),
        StatusCode::OK,
        ol_result(),
        edition_result(),
    )
    .await;
    // flaky-ok: courtesy 等待約 1.1 秒，遠大於 40ms 預算，預算必定先到期；tokio::time::timeout 會先輪詢內層，外層 500ms 不會搶先
    let source = provider(&url, true).with_provider_timeout(Duration::from_millis(40));
    let result = tokio::time::timeout(
        // flaky-ok: 同上，外層 500ms 只是防卡住的上限，預算先到期時內層先回傳錯誤
        Duration::from_millis(500),
        source.search("Synthetic ethics"),
    )
    .await;
    assert!(
        result.is_ok(),
        "the provider budget must include the courtesy queue, not restart for each HTTP request"
    );
    assert!(result.unwrap().is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        editions.load(Ordering::SeqCst),
        0,
        "cancel before sending an edition request after its budget expired"
    );
}

#[tokio::test]
async fn google_and_openlibrary_each_receive_their_own_timeout_budget() {
    use std::time::Duration;
    let (url, calls) =
        delayed_server(Duration::from_millis(1000), Duration::from_millis(1000)).await;
    let result = provider(&url, true)
        .with_provider_timeout(Duration::from_millis(1500))
        .search("Synthetic ethics")
        .await;
    assert!(result.unwrap().is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

fn synthetic_related_book() -> socrates_chat_backend::books::store::Book {
    serde_json::from_value(json!({"id":"00000000-0000-4000-8000-000000000001","work_id":"00000000-0000-4000-8000-000000000001","title":"Synthetic original","authors":"Original Author","language":"en","publication_year":null,"isbn":null,"source_url":null,"description":null,"recommendation_note":null,"created_by":null,"is_active":true,"external_sources":[{"source":"Open Library","source_id":"/books/OL1M"}],"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"})).unwrap()
}

#[tokio::test]
async fn related_editions_use_work_relations_without_google_or_guessing_translated_titles() {
    let calls = Arc::new(AtomicUsize::new(0));
    let google = calls.clone();
    let router=Router::new()
        .route("/volumes",get(move || { google.fetch_add(1,Ordering::SeqCst); async { Json(json!({"items":[]})) } }))
        .route("/books/OL1M.json",get(||async { Json(json!({"key":"/books/OL1M","works":[{"key":"/works/OL10W"},{"key":"/works/../../evil"}]})) }))
        .route("/search.json",get(||async {Json(json!({"docs":[{"key":"OL10W","title":"Synthetic work"}]}))}))
        .route("/works/OL10W/editions.json",get(||async {Json(json!({"entries":[
            {"key":"/books/OL1M","title":"Synthetic original"},
            {"key":"/books/OL2M","title":"合成中文譯本","languages":[{"key":"/languages/chi"}],"works":[{"key":"/works/OL10W"}]},
            {"key":"/books/OL3M","title":"Edición sintética","languages":[{"key":"/languages/spa"}],"works":[{"key":"/works/OL10W"}]},
            {"key":"/books/OL4M","title":"Wrong work","works":[{"key":"/works/OL99W"}]},
            {"key":"/books/../../evil","title":"Invalid key"}
        ]}))}));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let source =
        HttpBookSource::with_urls(None, format!("{url}/volumes"), format!("{url}/search.json"));
    let book = synthetic_related_book();
    let related = source.related(&book).await.unwrap();
    assert_eq!(related.len(), 2);
    assert!(
        related
            .iter()
            .any(|r| r.book.title == "合成中文譯本" && r.book.language.as_deref() == Some("chi"))
    );
    assert!(
        related
            .iter()
            .all(|r| r.work_id == "/works/OL10W" && r.book.authors.is_none())
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let mut title_only = book.clone();
    title_only.external_sources.clear();
    let found = source.related(&title_only).await.unwrap();
    assert!(found.iter().any(|r| r.book.title == "Edición sintética"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn related_lookup_failure_or_timeout_is_not_empty_success() {
    let (url, _) = server(StatusCode::OK, json!({"items":[]}), json!({"not_docs":[]})).await;
    let source =
        HttpBookSource::with_urls(None, format!("{url}/volumes"), format!("{url}/search.json"));
    let mut book = synthetic_related_book();
    book.external_sources.clear();
    assert!(source.related(&book).await.is_err());
    // flaky-ok: 逾時或解析失敗都必須是 Err（搜尋回應格式錯誤），這裡要擋的是變成空的成功；結果與機器快慢無關
    let source = source.with_provider_timeout(std::time::Duration::from_millis(1));
    assert!(source.related(&book).await.is_err());
}

#[tokio::test]
async fn recommendation_lookup_preserves_only_verified_provider_work_ids() {
    use socrates_chat_backend::books::sources::RecommendationSource;

    let mut edition = edition_result();
    edition["works"] = json!([{"key":"/works/OL42W"}]);
    let (url, google, ol, _) = detailed_server(
        StatusCode::OK,
        json!({"items":[{"id":"relevant-volume","volumeInfo":{
            "title":"Distributing opportunities","language":"en","description":"An introduction to social justice."
        }}]}).to_string(),
        StatusCode::OK,
        ol_result(),
        edition,
    ).await;
    let provider = provider(&url, true);
    let books = provider
        .search_recommendations(
            RecommendationSource::GoogleBooks,
            "\"Distributing opportunities\" \"Synthetic Author\"",
        )
        .await
        .unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].book.title, "Distributing opportunities");
    assert_eq!(ol.load(Ordering::SeqCst), 0);
    let books = provider
        .search_recommendations(
            RecommendationSource::OpenLibrary,
            "\"Synthetic ethics\" \"Synthetic Author\"",
        )
        .await
        .unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].work_id.as_deref(), Some("/works/OL42W"));
    assert_eq!(google.load(Ordering::SeqCst), 1);
    assert_eq!(ol.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn recommendation_resolves_only_authors_linked_by_the_verified_edition() {
    use socrates_chat_backend::books::sources::RecommendationSource;
    let router = Router::new()
        .route("/search.json", get(|| async { Json(ol_result()) }))
        .route(
            "/books/OL42M.json",
            get(|| async {
                let mut edition = edition_result();
                edition["authors"] =
                    json!([{"key":"/authors/OL7A"}, {"key":"https://invalid.test/author"}]);
                Json(edition)
            }),
        )
        .route(
            "/authors/OL7A.json",
            get(|| async { Json(json!({"key":"/authors/OL7A", "name":"Synthetic Author"})) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let books = provider(&url, true)
        .search_recommendations(
            RecommendationSource::OpenLibrary,
            "\"Synthetic ethics\" \"Synthetic Author\"",
        )
        .await
        .unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].book.authors.as_deref(), Some("Synthetic Author"));
}

async fn google_detail_server(
    detail: Value,
    status: StatusCode,
    delay: std::time::Duration,
) -> (String, Arc<AtomicUsize>) {
    let requests = Arc::new(AtomicUsize::new(0));
    let counted = requests.clone();
    let router = Router::new()
        .route("/volumes", get(move || async move {
            tokio::time::sleep(delay).await;
            Json(json!({"items":[{"id":"synthetic-volume","volumeInfo":{"title":"Search title","authors":["Stale Author"],"language":"zh-CN"}}]}))
        }))
        .route("/volumes/synthetic-volume", get(move |headers: HeaderMap| {
            assert_eq!(headers.get("x-goog-api-key").unwrap(), "synthetic-test-key");
            let detail = detail.clone();
            counted.fetch_add(1, Ordering::SeqCst);
            async move { tokio::time::sleep(delay).await; (status, Json(detail)) }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, requests)
}

#[tokio::test]
async fn teacher_search_uses_google_details_instead_of_search_metadata() {
    use std::time::Duration;

    for language in ["zh-TW", "zh"] {
        let (url, requests) = google_detail_server(
            json!({"id":"synthetic-volume", "volumeInfo": {
                "title":"Search title", "subtitle":"Verified subtitle",
                "authors":["Verified Author"], "language":language,
                "publishedDate":"2026-01-01", "description":"Verified description"
            }}),
            StatusCode::OK,
            Duration::ZERO,
        )
        .await;
        let books = provider(&url, true).search("Search title").await.unwrap();

        assert_eq!(books.len(), 1);
        assert_eq!(books[0].language.as_deref(), Some(language));
        assert_eq!(books[0].title, "Search title: Verified subtitle");
        assert_eq!(books[0].authors.as_deref(), Some("Verified Author"));
        assert_eq!(books[0].publication_year.as_deref(), Some("2026"));
        assert_eq!(
            books[0].description.as_deref(),
            Some("Verified description")
        );
        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn teacher_search_does_not_restore_missing_language_from_search_results() {
    use std::time::Duration;

    let (url, requests) = google_detail_server(
        json!({"id":"synthetic-volume", "volumeInfo":{"title":"Search title"}}),
        StatusCode::OK,
        Duration::ZERO,
    )
    .await;
    let books = provider(&url, true).search("Search title").await.unwrap();

    assert_eq!(books.len(), 1);
    assert!(books[0].language.is_none());
    assert!(books[0].authors.is_none());
    assert_eq!(requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn google_recommendation_details_must_match_id_and_do_not_inherit_search_metadata() {
    use socrates_chat_backend::books::sources::RecommendationSource;
    use std::time::Duration;
    for (id, count) in [("wrong-volume", 0), ("synthetic-volume", 1)] {
        let (url, requests) = google_detail_server(json!({"id":id,"volumeInfo":{"title":"Verified title", "subtitle":"Verified subtitle"}}), StatusCode::OK, Duration::ZERO).await;
        let books = provider(&url, true)
            .search_recommendations(RecommendationSource::GoogleBooks, "Synthetic title")
            .await
            .unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        assert_eq!(books.len(), count);
        if let Some(edition) = books.first() {
            assert_eq!(edition.book.title, "Verified title: Verified subtitle");
            assert!(edition.book.authors.is_none());
            assert!(edition.book.language.is_none());
        }
    }
}

#[tokio::test]
async fn google_recommendation_detail_errors_are_failures_not_empty_results() {
    use socrates_chat_backend::books::sources::RecommendationSource;
    use std::time::Duration;
    for (status, detail) in [
        (
            StatusCode::TOO_MANY_REQUESTS,
            json!({"error":"synthetic failure"}),
        ),
        (StatusCode::OK, json!({"error":{"code":503}})),
        (StatusCode::OK, json!([])),
    ] {
        let (url, _) = google_detail_server(detail, status, Duration::ZERO).await;
        assert!(
            provider(&url, true)
                .search_recommendations(RecommendationSource::GoogleBooks, "Synthetic title")
                .await
                .is_err()
        );
        let error = provider(&url, true)
            .search("Search title")
            .await
            .unwrap_err();
        assert_eq!(error.provider, RecommendationSource::GoogleBooks);
    }
}

#[tokio::test]
async fn google_recommendation_budget_covers_search_and_detail_together() {
    use socrates_chat_backend::books::sources::RecommendationSource;
    use std::time::Duration;
    let (url, requests) = google_detail_server(
        json!({"id":"synthetic-volume","volumeInfo":{"title":"Verified title"}}),
        StatusCode::OK,
        Duration::from_millis(300),
    )
    .await;
    // flaky-ok: 搜尋＋詳細兩次各 300ms，合計超過 500ms 預算，結果固定是 Err；機器慢時預算計時器同樣先到期，2 秒外層只是防卡住的上限
    let source = provider(&url, true).with_provider_timeout(Duration::from_millis(500));
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        source.search_recommendations(RecommendationSource::GoogleBooks, "Synthetic title"),
    )
    .await;
    assert!(result.unwrap().is_err());
    assert_eq!(requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn google_recommendation_isbn_only_fetches_matching_details_and_rechecks_isbn() {
    use axum::extract::{Path, Query};
    use socrates_chat_backend::books::sources::RecommendationSource;
    use std::collections::HashMap;
    use std::sync::Mutex;

    let calls = Arc::new(Mutex::new(Vec::new()));
    let searches = calls.clone();
    let details = calls.clone();
    let volume = |id: &str, isbn: &str| {
        json!({"id":id,"volumeInfo":{
            "title":"Synthetic ethics","authors":["Synthetic Author"],"language":"en",
            "industryIdentifiers":[{"identifier":isbn}]
        }})
    };
    let app = Router::new()
        .route(
            "/volumes",
            get(move |Query(params): Query<HashMap<String, String>>| {
                searches.lock().unwrap().push(params["q"].clone());
                async move {
                    Json(json!({"items":[
                        volume("other", "9780140449334"),
                        volume("matching", "0306406152"),
                        volume("stale", "9780306406157"),
                        {"id":"unknown"}
                    ]}))
                }
            }),
        )
        .route(
            "/volumes/{id}",
            get(move |Path(id): Path<String>| {
                details.lock().unwrap().push(id.clone());
                async move {
                    Json(volume(
                        &id,
                        if id == "matching" {
                            "9780306406157"
                        } else {
                            "9780140449334"
                        },
                    ))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let books = provider(&url, true)
        .search_recommendations(RecommendationSource::GoogleBooks, "0-306-40615-2")
        .await
        .unwrap();
    let mut calls = calls.lock().unwrap().clone();
    assert_eq!(calls[0], "isbn:9780306406157");
    calls[1..].sort();
    assert_eq!(calls[1..], ["matching", "stale"]);
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].book.source_id, "matching");
    assert_eq!(books[0].book.isbn.as_deref(), Some("9780306406157"));
}

#[tokio::test]
async fn absent_or_blank_google_key_uses_verified_openlibrary_editions() {
    for key in [None, Some("   ".into())] {
        let (url, g, o, e) = detailed_server(
            StatusCode::OK,
            json!({"totalItems":0}).to_string(),
            StatusCode::OK,
            ol_result(),
            edition_result(),
        )
        .await;
        let source =
            HttpBookSource::with_urls(key, format!("{url}/volumes"), format!("{url}/search.json"));
        let books = source.search("Synthetic ethics").await.unwrap();
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].source, "Open Library");
        assert_eq!(books[0].source_id, "/books/OL42M");
        assert_eq!(g.load(Ordering::SeqCst), 0);
        assert_eq!(o.load(Ordering::SeqCst), 1);
        assert_eq!(e.load(Ordering::SeqCst), 1);
    }
}

async fn raw_source_server(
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
    use socrates_chat_backend::{
        books::sources::{BookProvider, BookSourceError},
        observability::diagnostics::Failure,
    };
    use std::time::Duration;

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
        let (url, server) = raw_source_server(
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

    let (url, server) = raw_source_server(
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

    let (url, server) = raw_source_server(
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
async fn share_equivalent_searches_only_within_a_generation() {
    use socrates_chat_backend::books::sources::{search_cell, with_volume_cache};

    let first = with_volume_cache(None, async {
        let a = search_cell("Book  Title");
        let b = search_cell("book title");
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&search_cell("正義"), &search_cell("正义")));
        assert!(!Arc::ptr_eq(&search_cell("Book: Guide"), &a));
        assert!(a.get_or_try_init(|| async { Err(()) }).await.is_err());
        assert!(b.get().is_none());
        a
    })
    .await;
    with_volume_cache(None, async {
        assert!(!Arc::ptr_eq(&first, &search_cell("book title")));
    })
    .await;
}

#[tokio::test]
async fn concurrent_queries_share_only_successful_details_within_one_run() {
    use socrates_chat_backend::books::sources::{volume_cell, with_volume_cache};

    let first = with_volume_cache(None, async {
        let a = volume_cell("a");
        let b = volume_cell("a");
        assert!(!Arc::ptr_eq(&a, &volume_cell("b")));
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
        assert!(!Arc::ptr_eq(&first, &volume_cell("a")));
    })
    .await;
}

fn search_key_cipher() -> socrates_chat_backend::teacher_keys::crypto::KeyCipher {
    socrates_chat_backend::teacher_keys::crypto::KeyCipher::parse(
        "k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
    )
    .unwrap()
}

async fn seed_search_key_teacher(pool: &sqlx::PgPool, email: &str) -> uuid::Uuid {
    sqlx::query("INSERT INTO teachers(email) VALUES($1)")
        .bind(email)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query_scalar("INSERT INTO users(email) VALUES($1) RETURNING id")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn classroom_owner_then_system_then_env_and_no_cross_teacher_usage(pool: sqlx::PgPool) {
    use socrates_chat_backend::{
        books::search_keys::{BRAVE, GOOGLE, Plan, Rotations, lookup},
        system_ai::key_store,
        teacher_keys::store,
    };
    use std::sync::Mutex;
    use uuid::Uuid;

    let cipher = search_key_cipher();
    let owner = seed_search_key_teacher(&pool, "owner@example.org").await;
    let other = seed_search_key_teacher(&pool, "other@example.org").await;
    let classroom: Uuid = sqlx::query_scalar(
        "INSERT INTO classrooms(name,created_by) VALUES('synthetic',$1) RETURNING id",
    )
    .bind(owner)
    .fetch_one(&pool)
    .await
    .unwrap();
    store::add(&pool, &cipher, owner, GOOGLE, "owner")
        .await
        .unwrap();
    store::add(&pool, &cipher, other, GOOGLE, "other")
        .await
        .unwrap();
    key_store::add(&pool, &cipher, owner, GOOGLE, "system")
        .await
        .unwrap();
    key_store::add(&pool, &cipher, owner, BRAVE, "brave")
        .await
        .unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let app = Router::new().fallback(get(move |uri: axum::http::Uri, h: HeaderMap| {
        assert_eq!(uri.path(), "/");
        let id = h
            .get("x-goog-api-key")
            .or_else(|| h.get("x-subscription-token"))
            .unwrap()
            .to_str()
            .unwrap();
        seen.lock().unwrap().push(id.to_owned());
        let code = match id {
            "owner" => StatusCode::UNAUTHORIZED,
            "system" => StatusCode::TOO_MANY_REQUESTS,
            "env" | "brave" => StatusCode::OK,
            _ => panic!("wrong key"),
        };
        async move { (code, Json(json!({"totalItems":0,"web":{"results":[]}}))) }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let rotations = Rotations::default();
    let plan = Plan::resolve(&pool, &cipher, &rotations, None, Some(classroom)).await;
    let http = reqwest::Client::new();
    plan.run(async {
        lookup(http.get(&url), GOOGLE, "search", Some("env"), None)
            .await
            .unwrap();
        lookup(http.get(&url), GOOGLE, "detail", Some("env"), None)
            .await
            .unwrap();
        lookup(http.get(&url), BRAVE, "search", Some("unused"), None)
            .await
            .unwrap();
    })
    .await;
    assert_eq!(
        *calls.lock().unwrap(),
        ["owner", "system", "env", "env", "brave"]
    );
    let rows: Vec<(Uuid, i64)> =
        sqlx::query_as("SELECT classroom_id,requests FROM teacher_key_usage")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, [(classroom, 1)]);
    let counts: i64 = sqlx::query_scalar("SELECT sum(requests)::bigint FROM system_ai_usage")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(counts, 2);
    let next = Plan::resolve(&pool, &cipher, &rotations, None, Some(classroom)).await;
    assert!(!next.has(GOOGLE));
    assert!(next.has(BRAVE));
    server.abort();
}

#[sqlx::test]
async fn rotating_manual_search_has_no_classroom_and_personal_uses_system(pool: sqlx::PgPool) {
    use socrates_chat_backend::{
        books::search_keys::{GOOGLE, Plan, Rotations, attempts, available},
        system_ai::key_store,
        teacher_keys::store::{self, KeyStatus},
    };

    let cipher = search_key_cipher();
    let owner = seed_search_key_teacher(&pool, "manual@example.org").await;
    for secret in ["first", "second"] {
        store::add(&pool, &cipher, owner, GOOGLE, secret)
            .await
            .unwrap();
    }
    key_store::add(&pool, &cipher, owner, GOOGLE, "system")
        .await
        .unwrap();
    let rotations = Rotations::default();
    for expected in ["first", "second", "first"] {
        let plan = Plan::resolve(&pool, &cipher, &rotations, Some(owner), None).await;
        plan.run(async {
            let choices = attempts(GOOGLE, true);
            assert_eq!(choices[0].secret(), expected);
            choices[0].finish("search", Some(KeyStatus::Ok), None).await;
        })
        .await;
    }
    let rows: Vec<i64> = sqlx::query_scalar(
        "SELECT requests FROM teacher_key_usage WHERE classroom_id IS NULL ORDER BY requests",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows, [1, 2]);
    let personal = Plan::resolve(&pool, &cipher, &rotations, None, None).await;
    personal
        .run(async {
            assert!(attempts(GOOGLE, true).is_empty());
            assert_eq!(attempts(GOOGLE, false)[0].secret(), "system");
        })
        .await;
    assert!(!available(GOOGLE));
}

#[sqlx::test]
async fn shared_import_uses_system_google_only(pool: sqlx::PgPool) {
    use socrates_chat_backend::{
        books::search_keys::{GOOGLE, attempts},
        books::sources::{BookCandidate, BookSourceError},
        system_ai::key_store,
        teacher_keys::store,
    };

    struct SharedSource;
    #[async_trait::async_trait]
    impl BookSource for SharedSource {
        async fn search(&self, _: &str) -> Result<Vec<BookCandidate>, BookSourceError> {
            assert!(attempts(GOOGLE, true).is_empty());
            assert_eq!(attempts(GOOGLE, false)[0].secret(), "shared");
            Ok(vec![])
        }
    }
    let cipher = search_key_cipher();
    let owner = seed_search_key_teacher(&pool, "import@example.org").await;
    store::add(&pool, &cipher, owner, GOOGLE, "teacher")
        .await
        .unwrap();
    key_store::add(&pool, &cipher, owner, GOOGLE, "shared")
        .await
        .unwrap();
    let report = socrates_chat_backend::books::import::import_shared_csv(
        &pool,
        "title\nSynthetic import\n",
        &SharedSource,
        Some(&cipher),
    )
    .await
    .unwrap();
    assert_eq!(report.added, 1);
}

#[sqlx::test]
async fn cooling_brave_keys_require_unanimous_quota_exhaustion(pool: sqlx::PgPool) {
    use socrates_chat_backend::books::web_search::BookSearchError;
    use socrates_chat_backend::{
        books::search_keys::{BRAVE, GOOGLE, Plan, Rotations, attempts},
        system_ai::key_store,
        teacher_keys::store::{self, KeyStatus},
    };
    use uuid::Uuid;

    let cipher = search_key_cipher();
    let owner = seed_search_key_teacher(&pool, "cooldown@example.org").await;
    let classroom: Uuid = sqlx::query_scalar(
        "INSERT INTO classrooms(name,created_by) VALUES('synthetic',$1) RETURNING id",
    )
    .bind(owner)
    .fetch_one(&pool)
    .await
    .unwrap();
    let rotations = Rotations::default();
    let load = || Plan::resolve(&pool, &cipher, &rotations, None, Some(classroom));
    let openai = Some(("synthetic-model".into(), "synthetic-key".into()));

    // Keys for another service do not turn on web lookup.
    key_store::add(&pool, &cipher, owner, GOOGLE, "google")
        .await
        .unwrap();
    assert!(
        load()
            .await
            .web_search_with_fallback(true, openai.clone())
            .is_none()
    );

    store::add(&pool, &cipher, owner, BRAVE, "owner")
        .await
        .unwrap();
    key_store::add(&pool, &cipher, owner, BRAVE, "system")
        .await
        .unwrap();
    for reason in [
        KeyStatus::RateLimited,
        KeyStatus::Invalid,
        KeyStatus::QuotaExhausted,
    ] {
        sqlx::query(
            "UPDATE teacher_api_keys SET status='ok',status_at=NULL WHERE provider='brave_search'",
        )
        .execute(&pool)
        .await
        .unwrap();
        let plan = load().await;
        let (search, _) = plan.web_search_with_fallback(true, openai.clone()).unwrap();
        plan.run(async {
            let teacher = attempts(BRAVE, true);
            teacher[0].finish("search", Some(reason), None).await;
            for key in attempts(BRAVE, false) {
                key.finish("search", Some(KeyStatus::QuotaExhausted), None)
                    .await;
            }
            let result = search.search("Synthetic Author", "en").await;
            assert_eq!(
                matches!(result, Err(BookSearchError::QuotaExhausted)),
                reason == KeyStatus::QuotaExhausted
            );
        })
        .await;

        // Reload the persisted cooldowns as a new recommendation would.
        let plan = load().await;
        assert!(!plan.has(BRAVE));
        let (search, fallback) = plan.web_search_with_fallback(true, openai.clone()).unwrap();
        assert!(fallback.is_some());
        plan.run(async {
            assert!(attempts(BRAVE, true).is_empty());
            assert!(attempts(BRAVE, false).is_empty());
            let result = search.search("Synthetic Author", "en").await;
            assert_eq!(
                matches!(result, Err(BookSearchError::QuotaExhausted)),
                reason == KeyStatus::QuotaExhausted
            );
        })
        .await;
    }

    assert!(
        load()
            .await
            .web_search_with_fallback(false, openai)
            .is_none()
    );
}

#[sqlx::test]
async fn ol_only_caches_complete_empty_recommendation_searches(pool: sqlx::PgPool) {
    use socrates_chat_backend::books::sources::{RecommendationSource, with_volume_cache};
    let (url, server) = raw_source_server(
        StatusCode::OK,
        "{}".into(),
        StatusCode::OK,
        json!({"numFound":0,"docs":[]}).to_string(),
        false,
    )
    .await;
    let source =
        HttpBookSource::with_urls(None, format!("{url}/volumes"), format!("{url}/search.json"));
    let query = r#""Test Book" "Test Author""#;
    let search = || source.search_recommendations(RecommendationSource::OpenLibrary, query);
    assert!(
        with_volume_cache(Some(&pool), search())
            .await
            .unwrap()
            .is_empty()
    );
    server.abort();
    let _ = server.await;
    assert!(
        with_volume_cache(Some(&pool), search())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        with_volume_cache(Some(&pool), source.search(query))
            .await
            .is_err()
    );
    sqlx::query("UPDATE google_book_cache SET expires_at=now()-interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(with_volume_cache(Some(&pool), search()).await.is_err());
    assert!(with_volume_cache(Some(&pool), search()).await.is_err());
}

#[tokio::test]
async fn google_prioritizes_exact_title_and_author_without_dropping_uncertain_authors() {
    use socrates_chat_backend::books::sources::{search_cell, with_volume_cache};
    let body = json!({"items":[
        {"id":"partial","volumeInfo":{"title":"Justice and Society","authors":["Test Author"]}},
        {"id":"duplicate","volumeInfo":{"title":"Justice : The Choice","subtitle":"The Choice","authors":["Test Author"]}},
        {"id":"uncredited","volumeInfo":{"title":"Justice"}},
        {"id":"other","volumeInfo":{"title":"Justice","authors":["Different Writer"]}},
        {"id":"exact","volumeInfo":{"title":"Justice","authors":["Test Author"],"language":"fr"}}
    ]});
    let (url, _) = server(StatusCode::OK, body, json!({"docs":[]})).await;
    let source = provider(&url, true);
    with_volume_cache(None, async {
        for title in ["Justice", "Justice: The Choice"] {
            let query = format!(r#""{title}" "Test Author""#);
            source
                .first_google_for_author(&query, "Test Author")
                .await
                .unwrap();
            let cell = search_cell(&format!("{query}|author:Test Author"));
            let ids = cell.get().unwrap();
            if title == "Justice" {
                assert_eq!(ids, &["duplicate", "exact", "partial", "uncredited"]);
            } else {
                assert_eq!(ids.first().unwrap(), "duplicate");
            }
        }
    })
    .await;
}
