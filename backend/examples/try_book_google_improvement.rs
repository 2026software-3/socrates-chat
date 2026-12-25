//! Compare saved, source-supported corrections through the real recommendation lookup.
use axum::{
    Router,
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use serde_json::{Value, json};
use socrates_chat_backend::{
    books::sources::{BookSource, HttpBookSource, RecommendationSource},
    config::Config,
};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

fn query(title: &str, author: &str) -> String {
    format!(
        "\"{}\" \"{}\"",
        title.replace('"', " ").trim(),
        author.replace('"', " ").trim()
    )
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), &'static str> {
    let path = std::env::args()
        .nth(1)
        .ok_or("Pass saved verification result.json")?;
    let path = std::path::PathBuf::from(path);
    let data: Value = serde_json::from_slice(&std::fs::read(&path).map_err(|_| "Missing report")?)
        .map_err(|_| "Invalid report")?;
    let checks: Vec<Value> = serde_json::from_slice(
        &std::fs::read(path.with_file_name("evidence_checks.json"))
            .map_err(|_| "Missing evidence checks")?,
    )
    .map_err(|_| "Invalid checks")?;
    let config = Config::from_env().map_err(|_| "Configuration unavailable")?;
    let key = config
        .google_books_api_key
        .ok_or("Google Books key missing")?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "HTTP setup failed")?;
    let searches = Arc::new(AtomicUsize::new(0));
    let details = Arc::new(AtomicUsize::new(0));
    let count = searches.clone();
    let http = client.clone();
    let app = Router::new().route(
        "/volumes",
        get(
            move |Query(params): Query<HashMap<String, String>>, headers: HeaderMap| {
                let http = http.clone();
                let count = count.clone();
                async move {
                    count.fetch_add(1, Ordering::SeqCst);
                    relay(
                        http.get("https://www.googleapis.com/books/v1/volumes")
                            .query(&params)
                            .header(
                                "X-Goog-Api-Key",
                                headers
                                    .get("x-goog-api-key")
                                    .cloned()
                                    .unwrap_or_else(|| "".parse().unwrap()),
                            ),
                    )
                    .await
                }
            },
        ),
    );
    let count = details.clone();
    let app = app.route(
        "/volumes/{id}",
        get(move |Path(id): Path<String>, headers: HeaderMap| {
            let http = client.clone();
            let count = count.clone();
            async move {
                if !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return (StatusCode::BAD_REQUEST, axum::Json(json!({})));
                }
                count.fetch_add(1, Ordering::SeqCst);
                relay(
                    http.get(format!("https://www.googleapis.com/books/v1/volumes/{id}"))
                        .header(
                            "X-Goog-Api-Key",
                            headers
                                .get("x-goog-api-key")
                                .cloned()
                                .unwrap_or_else(|| "".parse().unwrap()),
                        ),
                )
                .await
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| "Local counter setup failed")?;
    let addr = listener
        .local_addr()
        .map_err(|_| "Local counter setup failed")?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let source = HttpBookSource::with_urls(
        Some(key),
        format!("http://{addr}/volumes"),
        "https://openlibrary.org/search.json".into(),
    );
    // Four supported book-page cases; other confirmed rows cite an encyclopedia or essay.
    let selected = [
        "dennett_title_variant",
        "searle_correct",
        "searle_title_variant",
        "searle_author_variant",
    ];
    let output_dir = path
        .parent()
        .ok_or("Missing output directory")?
        .join(format!(
            "google-{}",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%fZ")
        ));
    std::fs::create_dir(&output_dir).map_err(|_| "Output setup failed")?;
    let mut cache: HashMap<String, Value> = HashMap::new();
    let mut records = Vec::new();
    for id in selected {
        if !checks.iter().any(|r| {
            r["case_id"] == id
                && r["source_fields_and_quote_supported"] == true
                && r["model_status"] == "confirmed"
        }) {
            return Err("Selected correction failed evidence gate");
        }
        let original = data["cases"]
            .as_array()
            .and_then(|a| a.iter().find(|c| c["case_id"] == id))
            .ok_or("Missing original")?;
        let corrected = data["output"]["books"]
            .as_array()
            .and_then(|a| a.iter().find(|c| c["case_id"] == id))
            .ok_or("Missing correction")?;
        let before = query(
            original["title"].as_str().ok_or("Missing title")?,
            original["author"].as_str().ok_or("Missing author")?,
        );
        let after = corrected["isbn"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                query(
                    corrected["title"].as_str().unwrap_or(""),
                    corrected["author"].as_str().unwrap_or(""),
                )
            });
        for (phase, q) in [("before", before), ("after", after)] {
            let reused = cache.contains_key(&q);
            let result = if let Some(saved) = cache.get(&q) {
                saved.clone()
            } else {
                let s = searches.load(Ordering::SeqCst);
                let d = details.load(Ordering::SeqCst);
                let now = Instant::now();
                let response = source
                    .search_recommendations(RecommendationSource::GoogleBooks, &q)
                    .await;
                let (status,books)=match response {Ok(books)=>("ok",books.into_iter().map(|e|json!({"title":e.book.title,"authors":e.book.authors,"language":e.book.language,"isbn":e.book.isbn,"source_id":e.book.source_id})).collect::<Vec<_>>()),Err(_)=>("source_error",Vec::new())};
                let row = json!({"status":status,"search_requests":searches.load(Ordering::SeqCst)-s,"detail_requests":details.load(Ordering::SeqCst)-d,"elapsed_ms":now.elapsed().as_millis(),"books":books});
                cache.insert(q.clone(), row.clone());
                row
            };
            println!(
                "{id} {phase}: {} candidates, {} search + {} details{}",
                result["books"].as_array().map_or(0, Vec::len),
                result["search_requests"],
                result["detail_requests"],
                if reused { " (reused)" } else { "" }
            );
            records.push(
                json!({"case_id":id,"phase":phase,"query":q,"reused":reused,"result":result}),
            );
            std::fs::write(output_dir.join("results.json"),serde_json::to_vec_pretty(&json!({"records":records,"actual_search_requests":searches.load(Ordering::SeqCst),"actual_detail_requests":details.load(Ordering::SeqCst)})).map_err(|_|"Encoding failed")?).map_err(|_|"Write failed")?;
            if result["status"] != "ok" {
                server.abort();
                return Err("Source failure; saved partial report and stopped");
            }
            if !reused {
                tokio::time::sleep(Duration::from_millis(1100)).await;
            }
        }
    }
    server.abort();
    println!("Report: {}", output_dir.join("results.json").display());
    Ok(())
}

async fn relay(request: reqwest::RequestBuilder) -> (StatusCode, axum::Json<Value>) {
    let Ok(response) = request.send().await else {
        return (StatusCode::BAD_GATEWAY, axum::Json(json!({})));
    };
    let status = response.status();
    if !status.is_success() {
        return (status, axum::Json(json!({})));
    }
    match response.json::<Value>().await {
        Ok(body) => (status, axum::Json(body)),
        Err(_) => (StatusCode::BAD_GATEWAY, axum::Json(json!({}))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_queries_keep_production_quoting_and_strip_embedded_quotes() {
        assert_eq!(query(" Book ", " A\"uthor "), "\"Book\" \"A uthor\"");
    }
}
