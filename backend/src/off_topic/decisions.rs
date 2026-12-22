//! OpenAI Decisions API（`POST /v1/decisions`）：對一個是非題回傳機率。

use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::json;

use super::{DECISION, INSTRUCTIONS, Input, valid};
use crate::ai::{AiError, pii::mask};

#[derive(Deserialize)]
struct Response {
    answers: Vec<Answer>,
}

/// 模型拒答時 `type` 是 `refusal`、沒有機率，視為檢查失敗。
#[derive(Deserialize)]
struct Answer {
    name: Option<String>,
    probability: Option<f64>,
}

fn client() -> Result<&'static reqwest::Client, AiError> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let created = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| AiError::transport(&e))?;
    Ok(CLIENT.get_or_init(|| created))
}

/// 呼叫端負責逾時。`base` 以 `/` 結尾。
pub(crate) async fn probability(
    base: &str,
    key: &str,
    model: &str,
    input: Input,
) -> Result<f64, AiError> {
    let response = client()?
        .post(format!("{base}decisions"))
        .bearer_auth(key)
        .json(&json!({
            "model": model,
            "input": [{"role": "user", "content": [{"type": "input_json", "data": {
                "topic": mask(input.topic),
                "question": mask(input.question),
                "answer": mask(input.answer),
            }}]}],
            "questions": [{"type": "predicate", "name": DECISION, "instructions": INSTRUCTIONS}],
        }))
        .send()
        .await
        .map_err(|e| AiError::transport(&e))?;
    if !response.status().is_success() {
        return Err(AiError::response(response).await);
    }
    let body: Response = response
        .json()
        .await
        .map_err(|_| AiError::invalid_output())?;
    body.answers
        .into_iter()
        .find(|a| a.name.as_deref() == Some(DECISION))
        .and_then(|a| a.probability)
        .and_then(valid)
        .ok_or_else(AiError::invalid_output)
}

#[cfg(test)]
mod tests {
    use axum::{Json, Router, http::HeaderMap, http::StatusCode, routing::post};
    use serde_json::Value;

    use super::*;
    use crate::observability::diagnostics::Failure;

    async fn ask(status: StatusCode, body: Value) -> (Result<f64, AiError>, Value) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let app = Router::new().route(
            "/v1/decisions",
            post(
                move |headers: HeaderMap, Json(request): Json<Value>| async move {
                    assert_eq!(headers["authorization"], "Bearer test-key");
                    tx.send(request).unwrap();
                    (status, Json(body))
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let input = Input {
            topic: "電車難題".into(),
            question: "為什麼？".into(),
            answer: "寄到 student@example.com".into(),
        };
        let result = probability(&base, "test-key", "decision-model", input).await;
        server.abort();
        (result, rx.recv().await.unwrap())
    }

    #[tokio::test]
    async fn sends_one_masked_predicate_and_reads_its_probability() {
        let (result, request) = ask(
            StatusCode::OK,
            json!({"answers": [{"type": "predicate", "name": "off_topic", "probability": 0.95}]}),
        )
        .await;
        assert_eq!(result.unwrap(), 0.95);
        assert_eq!(request["model"], "decision-model");
        assert_eq!(request["questions"][0]["type"], "predicate");
        let data = &request["input"][0]["content"][0]["data"];
        assert_eq!(data["topic"], "電車難題");
        assert!(
            !data["answer"]
                .as_str()
                .unwrap()
                .contains("student@example.com")
        );
    }

    #[tokio::test]
    async fn refusals_bad_values_and_http_errors_are_failures() {
        for answers in [
            json!([{"type": "refusal", "name": "off_topic"}]),
            json!([{"type": "predicate", "name": "off_topic", "probability": 1.5}]),
            json!([]),
        ] {
            let (result, _) = ask(StatusCode::OK, json!({"answers": answers})).await;
            assert_eq!(result.unwrap_err().class, Failure::InvalidOutput);
        }
        let (result, _) = ask(StatusCode::UNAUTHORIZED, json!({})).await;
        assert_eq!(result.unwrap_err().class, Failure::InvalidKey);
    }
}
