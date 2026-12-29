use crate::common;

use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const GENERATED: &str = r#"{"d1":{"name":"Conservation","description":"How a decision handles conservation.","rubric":{"1":"Evidence 1 for criterion 1","2":"Evidence 2 for criterion 1","3":"Evidence 3 for criterion 1","4":"Evidence 4 for criterion 1","5":"Evidence 5 for criterion 1"}},"d2":{"name":"Fairness","description":"How a decision handles fairness.","rubric":{"1":"Evidence 1 for criterion 2","2":"Evidence 2 for criterion 2","3":"Evidence 3 for criterion 2","4":"Evidence 4 for criterion 2","5":"Evidence 5 for criterion 2"}},"d3":{"name":"Urgency","description":"How a decision handles urgency.","rubric":{"1":"Evidence 1 for criterion 3","2":"Evidence 2 for criterion 3","3":"Evidence 3 for criterion 3","4":"Evidence 4 for criterion 3","5":"Evidence 5 for criterion 3"}},"d4":{"name":"Consultation","description":"How a decision handles consultation.","rubric":{"1":"Evidence 1 for criterion 4","2":"Evidence 2 for criterion 4","3":"Evidence 3 for criterion 4","4":"Evidence 4 for criterion 4","5":"Evidence 5 for criterion 4"}},"d5":{"name":"Long-term planning","description":"How a decision handles long-term planning.","rubric":{"1":"Evidence 1 for criterion 5","2":"Evidence 2 for criterion 5","3":"Evidence 3 for criterion 5","4":"Evidence 4 for criterion 5","5":"Evidence 5 for criterion 5"}},"d6":{"name":"Transparency","description":"How a decision handles transparency.","rubric":{"1":"Evidence 1 for criterion 6","2":"Evidence 2 for criterion 6","3":"Evidence 3 for criterion 6","4":"Evidence 4 for criterion 6","5":"Evidence 5 for criterion 6"}}}"#;
const EN: &str = r#"{"d1_name":"Conservation","d1_description":"Conserve water","d2_name":"Fairness","d2_description":"Share fairly","d3_name":"Urgency","d3_description":"Act now","d4_name":"Consultation","d4_description":"Ask affected people","d5_name":"Planning","d5_description":"Plan ahead","d6_name":"Transparency","d6_description":"Explain decisions"}"#;
const ES: &str = r#"{"d1_name":"Conservación","d1_description":"Conservar agua","d2_name":"Equidad","d2_description":"Distribuir con equidad","d3_name":"Urgencia","d3_description":"Actuar ya","d4_name":"Consulta","d4_description":"Escuchar a los afectados","d5_name":"Planificación","d5_description":"Planificar a largo plazo","d6_name":"Transparencia","d6_description":"Explicar las decisiones"}"#;

async fn settle(ai: &FakeAi, requests: usize) {
    wait_until_ai_called(ai, requests).await;
    wait_until_background_idle().await;
}

async fn create(app: &axum::Router, cookie: &str) -> String {
    let response = send(
        app,
        json_req(
            "POST",
            "/api/topics",
            Some(cookie),
            Some(json!({"title": "Who should allocate a scarce water supply?"})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    json_body(response).await["id"].as_str().unwrap().to_owned()
}

#[sqlx::test]
async fn creating_a_topic_attempts_generation_and_keeps_the_topic_when_ai_fails(pool: PgPool) {
    let ai = FakeAi::with(vec![Script::Fail, Script::Fail]);
    let app = test_app_with_ai(pool, ai.clone());
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    settle(&ai, 2).await;
    assert_eq!(ai.requests.lock().unwrap().len(), 2);
    let result = json_body(
        send(
            &app,
            get(
                &format!("/api/topics/{id}/dimensions"),
                Some(&actors.teacher),
            ),
        )
        .await,
    )
    .await;
    assert!(result["dimensions"].is_null());
}

#[sqlx::test]
async fn retry_persists_a_complete_translated_set_and_cannot_replace_it(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Script::Reply(vec!["[]"]),
        Script::Fail,
        Script::Reply(vec![GENERATED]),
        Script::Reply(vec![EN]),
        Script::Reply(vec![ES]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    settle(&ai, 2).await;
    let path = format!("/api/topics/{id}/dimensions");
    let retry = format!("{path}/retry");
    let accepted = send(&app, json_req("POST", &retry, Some(&actors.teacher), None)).await;
    assert_eq!(accepted.status(), StatusCode::ACCEPTED);
    let job = json_body(accepted).await;
    let done = wait_for_job(&app, &actors.teacher, job["job_id"].as_str().unwrap()).await;
    assert_eq!(done["status"], "ready");
    let view = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    let dimensions = view["dimensions"].as_array().unwrap();
    assert_eq!(
        dimensions
            .iter()
            .map(|d| d["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["d1", "d2", "d3", "d4", "d5", "d6"]
    );
    assert_eq!(dimensions[0]["name"]["en"], "Conservation");
    assert_eq!(dimensions[0]["name"]["es"], "Conservación");
    assert_eq!(dimensions[0]["rubric"].as_array().unwrap().len(), 5);
    assert_eq!(view["pending_languages"], json!([]));
    assert_eq!(
        view["prompt_version"],
        socrates_chat_backend::catalog::topic_dimensions::STANCE_VERSION
    );
    let persisted: Value = sqlx::query_scalar("SELECT dimensions FROM topics WHERE id = $1")
        .bind(Uuid::parse_str(&id).unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(persisted, view["dimensions"]);
    let again = send(&app, json_req("POST", &retry, Some(&actors.teacher), None)).await;
    let again = json_body(again).await;
    wait_for_job(&app, &actors.teacher, again["job_id"].as_str().unwrap()).await;
    let repeated = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert_eq!(repeated, view);
    assert_eq!(ai.requests.lock().unwrap().len(), 5);
    sqlx::migrate!().run(&pool).await.unwrap();
}

/// 回歸（staging 2026-12-08）：產生時西文翻譯失敗，`pending_languages` 一直停在 `["es"]`，西文欄位是中文，
/// 重試也不會補（維度已完成就直接返回）。重試時只補待完成語言的名稱與說明，評分準則不動。
#[sqlx::test]
async fn retry_backfills_translations_that_failed_during_generation(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Script::Reply(vec![GENERATED]),
        Script::Fail,
        Script::Fail,
        Script::Reply(vec![EN]),
        Script::Reply(vec![ES]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    settle(&ai, 3).await;
    let path = format!("/api/topics/{id}/dimensions");
    let before = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert_eq!(before["pending_languages"], json!(["en", "es"]));
    assert_eq!(before["dimensions"][0]["name"]["es"], "Conservation");

    let accepted = send(
        &app,
        json_req(
            "POST",
            &format!("{path}/retry"),
            Some(&actors.teacher),
            None,
        ),
    )
    .await;
    assert_eq!(accepted.status(), StatusCode::ACCEPTED);
    let job = json_body(accepted).await;
    let done = wait_for_job(&app, &actors.teacher, job["job_id"].as_str().unwrap()).await;
    assert_eq!(done["status"], "ready", "{done}");

    let after = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert_eq!(after["pending_languages"], json!([]));
    assert_eq!(after["dimensions"][0]["name"]["en"], "Conservation");
    assert_eq!(
        after["dimensions"][0]["description"]["en"],
        "Conserve water"
    );
    assert_eq!(after["dimensions"][0]["name"]["es"], "Conservación");
    assert_eq!(
        after["dimensions"][5]["description"]["es"],
        "Explicar las decisiones"
    );
    for (a, b) in before["dimensions"]
        .as_array()
        .unwrap()
        .iter()
        .zip(after["dimensions"].as_array().unwrap())
    {
        assert_eq!(a["name"]["zh_tw"], b["name"]["zh_tw"]);
        assert_eq!(a["rubric"], b["rubric"]);
    }
    assert_eq!(ai.requests.lock().unwrap().len(), 5);
}

#[sqlx::test]
async fn edits_are_localized_and_a_conversation_permanently_locks_the_rubric(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Script::Reply(vec![GENERATED]),
        Script::Fail,
        Script::Fail,
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    settle(&ai, 3).await;
    let path = format!("/api/topics/{id}/dimensions");
    let view = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    let mut edits = view["dimensions"].as_array().unwrap().iter().map(|item| json!({
        "id": item["id"], "name": item["name"]["en"], "description": item["description"]["en"],
        "rubric": item["rubric"],
    })).collect::<Vec<_>>();
    assert!(
        view["pending_languages"]
            .as_array()
            .unwrap()
            .contains(&json!("en"))
    );
    edits[0]["name"] = json!("Water conservation");
    assert_eq!(view["rubric_language"], "zh-TW");
    let patch = |edits: &[Value]| {
        json_req(
            "PATCH",
            &path,
            Some(&actors.teacher),
            Some(json!({"language":"en", "dimensions": edits})),
        )
    };
    let updated = send(&app, patch(&edits)).await;
    assert_eq!(updated.status(), StatusCode::OK);
    let updated = json_body(updated).await;
    assert_eq!(updated["dimensions"][0]["name"]["en"], "Water conservation");
    assert_eq!(
        updated["dimensions"][0]["name"]["zh_tw"],
        view["dimensions"][0]["name"]["zh_tw"]
    );
    assert_eq!(updated["pending_languages"], json!(["es"]));

    let mut foreign = edits.clone();
    foreign[0]["rubric"][0] = json!("Mentions reducing waste");
    assert_eq!(
        send(&app, patch(&foreign)).await.status(),
        StatusCode::BAD_REQUEST
    );
    let unchanged = updated["dimensions"].as_array().unwrap().iter().map(|item| json!({
        "id": item["id"], "name": item["name"]["es"], "description": item["description"]["es"],
    })).collect::<Vec<_>>();
    let kept = json_body(
        send(
            &app,
            json_req(
                "PATCH",
                &path,
                Some(&actors.teacher),
                Some(json!({"language":"es", "dimensions": unchanged})),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(kept["pending_languages"], json!(["es"]));
    let source_edits = |rubric: &str| -> Vec<Value> {
        updated["dimensions"].as_array().unwrap().iter().enumerate().map(|(i, item)| json!({
            "id": item["id"], "name": item["name"]["zh_tw"], "description": item["description"]["zh_tw"],
            "rubric": if i == 0 { json!([rubric, item["rubric"][1], item["rubric"][2], item["rubric"][3], item["rubric"][4]]) } else { item["rubric"].clone() },
        })).collect()
    };
    let source = |edits: &[Value]| {
        json_req(
            "PATCH",
            &path,
            Some(&actors.teacher),
            Some(json!({"language":"zh-TW", "dimensions": edits})),
        )
    };
    assert_eq!(
        send(&app, source(&source_edits("Mentions reducing waste")))
            .await
            .status(),
        StatusCode::OK
    );

    let student = seed_user(&pool, "dimension-lock@example.com").await;
    let conversation: Uuid = sqlx::query_scalar(
        "INSERT INTO conversations (user_id, topic_id, title) VALUES ($1, $2, 'Test') RETURNING id",
    )
    .bind(student)
    .bind(Uuid::parse_str(&id).unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(conversation)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        send(&app, source(&source_edits("A changed criterion")))
            .await
            .status(),
        StatusCode::CONFLICT
    );
    edits.pop();
    assert_eq!(
        send(&app, patch(&edits)).await.status(),
        StatusCode::BAD_REQUEST
    );
    edits = updated["dimensions"].as_array().unwrap().iter().map(|item| json!({
        "id": item["id"], "name": item["name"]["en"], "description": item["description"]["en"],
    })).collect();
    edits[0]["description"] = json!("Notice opportunities to conserve water.");
    let revised = send(&app, patch(&edits)).await;
    assert_eq!(revised.status(), StatusCode::OK);
    assert_eq!(json_body(revised).await["locked"], true);
    assert_eq!(ai.requests.lock().unwrap().len(), 3);
}

#[sqlx::test]
async fn only_teachers_and_administrators_can_manage_topic_dimensions(pool: PgPool) {
    let app = test_app(pool);
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    let path = format!("/api/topics/{id}/dimensions");
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(actors.student.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.outsider.as_str()), StatusCode::FORBIDDEN),
    ] {
        for (method, path) in [
            ("GET", path.clone()),
            ("PATCH", path.clone()),
            ("POST", format!("{path}/retry")),
        ] {
            let request = json_req(
                method,
                &path,
                cookie,
                (method == "PATCH").then(|| json!({})),
            );
            assert_eq!(send(&app, request).await.status(), status);
        }
    }
    assert_eq!(
        send(&app, get(&path, Some(&actors.admin))).await.status(),
        StatusCode::OK
    );
    let doc = json_body(send(&app, get("/api/openapi.json", None)).await).await;
    assert!(doc["paths"]["/api/topics/{id}/dimensions"]["patch"]["requestBody"].is_object());
    assert!(doc["paths"]["/api/topics/{id}/dimensions"]["patch"]["responses"]["409"].is_object());
}

#[sqlx::test]
async fn changing_the_topic_text_discards_unlocked_dimensions_only(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Script::Reply(vec![GENERATED]),
        Script::Fail,
        Script::Fail,
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    settle(&ai, 3).await;
    let path = format!("/api/topics/{id}/dimensions");
    let view = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert!(view["dimensions"].is_array());
    let rename = |title: &str| {
        json_req(
            "PATCH",
            &format!("/api/topics/{id}"),
            Some(&actors.teacher),
            Some(json!({"title": title})),
        )
    };
    assert_eq!(
        send(&app, rename("A different question")).await.status(),
        StatusCode::OK
    );
    settle(&ai, 5).await;
    let view = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert!(view["dimensions"].is_null());
    assert_eq!(view["pending_languages"], json!([]));

    sqlx::query("UPDATE topics SET dimensions = (SELECT jsonb_agg(jsonb_build_object('id', 'd' || n,
            'name', jsonb_build_object('zh_tw','a','en','a','es','a'),
            'description', jsonb_build_object('zh_tw','a','en','a','es','a'),
            'rubric', jsonb_build_array('1','2','3','4','5')) ORDER BY n) FROM generate_series(1, 6) n),
            dimensions_prompt_version = 'v', dimensions_language = 'zh-TW', has_had_conversation = true
         WHERE id = $1")
        .bind(Uuid::parse_str(&id).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        send(&app, rename("Another title")).await.status(),
        StatusCode::OK
    );
    let view = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert!(view["dimensions"].is_array());
}

#[sqlx::test]
async fn generation_reads_the_guiding_questions_not_the_old_description(pool: PgPool) {
    let ai = FakeAi::with(vec![Script::Reply(vec![GENERATED])]);
    let app = test_app_with_ai(pool, ai.clone());
    let actors = seed_actors(&app).await;
    let response = send(
        &app,
        json_req(
            "POST",
            "/api/topics",
            Some(&actors.teacher),
            Some(json!({
                "title": "水資源",
                "description": "舊說明DESC不該再出現",
                "guiding_questions": ["問題甲", "問題乙"]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    settle(&ai, 1).await;

    let requests = ai.requests.lock().unwrap();
    let content = &requests[0].messages[0].content;
    let payload: Value = serde_json::from_str(content).unwrap();
    assert_eq!(payload["guiding_questions"], json!(["問題甲", "問題乙"]));
    assert!(!content.contains("舊說明DESC"));
}

#[sqlx::test]
async fn changing_guiding_questions_discards_unlocked_dimensions_and_regenerates(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Script::Reply(vec![GENERATED]),
        Script::Fail,
        Script::Fail,
    ]);
    let app = test_app_with_ai(pool, ai.clone());
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    settle(&ai, 3).await;
    let path = format!("/api/topics/{id}/dimensions");
    let view = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert!(view["dimensions"].is_array());

    let response = send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/topics/{id}"),
            Some(&actors.teacher),
            Some(json!({"guiding_questions": ["新的引導問題"]})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    settle(&ai, 5).await;

    let view = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert!(
        view["dimensions"].is_null(),
        "改了引導問題，沒鎖定的舊維度要丟掉"
    );
    let requests = ai.requests.lock().unwrap();
    assert!(
        requests
            .iter()
            .any(|r| r.messages[0].content.contains("新的引導問題")),
        "改了引導問題就重新產生維度，請求要帶新的引導問題"
    );
}

#[sqlx::test]
async fn a_failed_generation_marks_the_job_failed_and_a_running_one_is_joined(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Script::Fail,
        Script::Fail,
        Script::Fail,
        Script::Fail,
        Script::Hang,
    ]);
    let app = test_app_with_ai(pool, ai.clone());
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    settle(&ai, 2).await;
    let retry = format!("/api/topics/{id}/dimensions/retry");

    let accepted = send(&app, json_req("POST", &retry, Some(&actors.teacher), None)).await;
    assert_eq!(accepted.status(), StatusCode::ACCEPTED);
    let job = json_body(accepted).await;
    let failed = wait_for_job(&app, &actors.teacher, job["job_id"].as_str().unwrap()).await;
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["error_code"], "ai_unavailable");

    let first = send(&app, json_req("POST", &retry, Some(&actors.teacher), None)).await;
    assert_eq!(first.status(), StatusCode::ACCEPTED);
    let first = json_body(first).await;
    wait_until_ai_called(&ai, 5).await;
    let second = send(&app, json_req("POST", &retry, Some(&actors.teacher), None)).await;
    assert_eq!(second.status(), StatusCode::OK);
    assert_eq!(json_body(second).await["job_id"], first["job_id"]);

    let active =
        json_body(send(&app, get("/api/ai-jobs/active", Some(&actors.teacher))).await).await;
    assert!(active["jobs"].as_array().unwrap().iter().any(|j| {
        j["kind"] == "topic_dimensions"
            && j["status"] == "pending"
            && j["scope"]["topic_id"] == id.as_str()
    }));
}

#[sqlx::test]
async fn database_rejects_incomplete_localizations_and_rubrics(pool: PgPool) {
    // sqlx::test migrates a fresh database; running again must be harmless.
    sqlx::migrate!().run(&pool).await.unwrap();
    let drafts: std::collections::BTreeMap<String, Value> =
        serde_json::from_str(GENERATED).unwrap();
    let original = json!(drafts.iter().map(|(id, draft)| json!({
        "id": id,
        "name": { "zh_tw": draft["name"], "en": draft["name"], "es": draft["name"] },
        "description": { "zh_tw": draft["description"], "en": draft["description"], "es": draft["description"] },
        "rubric": draft["rubric"].as_object().unwrap().values().collect::<Vec<_>>(),
    })).collect::<Vec<_>>());
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO topics (title, dimensions, dimensions_prompt_version, dimensions_language) VALUES ('Synthetic test', $1, 'test', 'en') RETURNING id"
    ).bind(&original).fetch_one(&pool).await.unwrap();
    let mut invalid = Vec::new();
    for field in ["name", "description"] {
        for language in ["zh_tw", "en", "es"] {
            for value in [
                Value::Null,
                json!(""),
                json!("   "),
                json!("\t\n"),
                json!(42),
                json!("x".repeat(501)),
            ] {
                let mut dimensions = original.clone();
                dimensions[0][field][language] = value;
                invalid.push(dimensions);
            }
            let mut dimensions = original.clone();
            dimensions[0][field]
                .as_object_mut()
                .unwrap()
                .remove(language);
            invalid.push(dimensions);
        }
    }
    for rubric in [
        Value::Null,
        json!([]),
        json!(["1", "2", "3", "4"]),
        json!(["1", "2", "3", "4", "5", "6"]),
        json!(["1", "2", "3", "4", ""]),
        json!([1, 2, 3, 4, 5]),
    ] {
        let mut dimensions = original.clone();
        dimensions[0]["rubric"] = rubric;
        invalid.push(dimensions);
    }
    for dimensions in invalid {
        let error = sqlx::query("UPDATE topics SET dimensions = $2 WHERE id = $1")
            .bind(id)
            .bind(&dimensions)
            .execute(&pool)
            .await
            .expect_err("incomplete dimension data must be rejected");
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("23514")
        );
    }
    let persisted: Value = sqlx::query_scalar("SELECT dimensions FROM topics WHERE id = $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(persisted, original);
}

#[sqlx::test]
async fn invalid_edit_contracts_leave_the_stored_dimensions_unchanged(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Script::Reply(vec![GENERATED]),
        Script::Reply(vec![EN]),
        Script::Reply(vec![ES]),
    ]);
    let app = test_app_with_ai(pool, ai);
    let actors = seed_actors(&app).await;
    let id = create(&app, &actors.teacher).await;
    wait_until_background_idle().await;
    let path = format!("/api/topics/{id}/dimensions");
    let original = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    let edits: Vec<Value> = original["dimensions"].as_array().unwrap().iter().map(|item| json!({
        "id": item["id"], "name": item["name"]["en"], "description": item["description"]["en"],
    })).collect();
    let valid = json!({"language": "en", "dimensions": edits});
    let mut invalid = vec![json!({}), json!({"language": "fr", "dimensions": edits})];
    for dimensions in [
        json!(&edits[..5]),
        json!([edits.clone(), vec![edits[0].clone()]].concat()),
    ] {
        invalid.push(json!({"language": "en", "dimensions": dimensions}));
    }
    for (field, value) in [
        ("id", json!("d2")),
        ("name", json!(" ")),
        ("description", json!("x".repeat(501))),
        ("rubric", json!(["one"])),
        ("extra", json!(true)),
    ] {
        let mut body = valid.clone();
        body["dimensions"][0][field] = value;
        invalid.push(body);
    }
    for body in invalid {
        assert_json_error(
            send(
                &app,
                json_req("PATCH", &path, Some(&actors.teacher), Some(body)),
            )
            .await,
            StatusCode::BAD_REQUEST,
            "invalid_dimensions",
        )
        .await;
    }
    let current = json_body(send(&app, get(&path, Some(&actors.teacher))).await).await;
    assert_eq!(current, original);
    let absent = format!("/api/topics/{}/dimensions", Uuid::new_v4());
    assert_json_error(
        send(
            &app,
            json_req("PATCH", &absent, Some(&actors.teacher), Some(valid)),
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
}

/// 正式環境的舊資料可能有不完整的維度：部署不能因此失敗，學生也要能照常開始對話。
#[tokio::test]
async fn content_check_migration_keeps_incomplete_old_rows_usable() {
    const VERSION: i64 = 20261230020000;
    with_empty_test_db(|pool| async move {
        let all = sqlx::migrate!();
        sqlx::migrate::Migrator::with_migrations(
            all.iter().filter(|m| m.version != VERSION).cloned().collect(),
        )
        .run(&pool)
        .await
        .unwrap();
        let old: Uuid = sqlx::query_scalar(
            "INSERT INTO topics (title, dimensions, dimensions_prompt_version, dimensions_language)
             SELECT '合成舊題目', jsonb_agg(jsonb_build_object('id', 'd' || n,
                'name', jsonb_build_object('zh_tw', '甲'), 'description', '{}'::jsonb,
                'rubric', '[]'::jsonb) ORDER BY n), 'topic-dimensions-v1', 'zh-TW'
             FROM generate_series(1, 6) n RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let before: Value = sqlx::query_scalar("SELECT dimensions FROM topics WHERE id = $1")
            .bind(old)
            .fetch_one(&pool)
            .await
            .unwrap();

        all.run(&pool).await.unwrap();
        all.run(&pool).await.unwrap();

        // 上下架與開始對話都會更新題目列
        sqlx::query("UPDATE topics SET is_active = false, dimensions = dimensions WHERE id = $1")
            .bind(old)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "WITH student AS (INSERT INTO users (email) VALUES ('old-topic@example.com') RETURNING id)
             INSERT INTO conversations (user_id, topic_id, title) SELECT id, $1, '合成對話' FROM student",
        )
        .bind(old)
        .execute(&pool)
        .await
        .unwrap();
        let (locked, after): (bool, Value) =
            sqlx::query_as("SELECT has_had_conversation, dimensions FROM topics WHERE id = $1")
                .bind(old)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(locked);
        assert_eq!(after, before);

        let error = sqlx::query(
            "UPDATE topics SET dimensions = jsonb_set(dimensions, '{0,name,en}', '\"a\"') WHERE id = $1",
        )
        .bind(old)
        .execute(&pool)
        .await
        .expect_err("a changed value must be complete");
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("23514")
        );
    })
    .await;
}
