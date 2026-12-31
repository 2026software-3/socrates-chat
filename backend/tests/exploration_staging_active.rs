//! 指定教室的動態維度模式（staging 體驗用，release build 也能開）與結構化串流回覆。合成資料。
mod common;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{argument_registry::Registry, chat::opening};
use sqlx::{PgPool, types::Json};
use uuid::Uuid;

/// 只開指定教室，不開 dynamic-experiment：模擬 staging 的設定。
fn config(classrooms: Vec<Uuid>) -> socrates_chat_backend::config::Config {
    let mut c = test_config();
    c.exploration_active_classrooms = classrooms;
    c
}

fn batch() -> Value {
    json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"none","major_change":false,"context_incomplete":false})
}

fn first() -> Value {
    let mut b = batch();
    b["branch_operations"] = json!([{"op":"ADD","reference":"a","proposition":"Prefer pulling","label":"Preference","evidence":"prefer"}]);
    b["events"] = json!([{"branch":"a","kind":"CORE_CLAIM","proposition":"Prefer pulling","evidence":"prefer","previous_question_id":null}]);
    b["debt_operations"] = json!([{"op":"OPEN","branch":"a","kind":"REASON_MISSING","question":"Why prefer pulling?","evidence":"prefer","source_event":"event:0","critical":true}]);
    b["next_question"] = json!({"text":"Why do you prefer it?","branch":"a","debt":"debt:0","opens_topic":false,"pending_label":null});
    b["current_topic_status"] = json!("open");
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    b
}

async fn state_row(pool: &PgPool, id: &str) -> Option<(String, Json<Registry>)> {
    sqlx::query_as("SELECT mode, state FROM exploration_states WHERE conversation_id=$1")
        .bind(id.parse::<Uuid>().unwrap())
        .fetch_optional(pool)
        .await
        .unwrap()
}

async fn actors(pool: &PgPool) -> Actors {
    seed_actors(&test_app(pool.clone())).await
}

#[sqlx::test]
async fn only_new_conversations_in_listed_classrooms_become_dynamic(pool: PgPool) {
    let a = actors(&pool).await;
    let listed = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![]),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = start_conversation(&listed, &a).await;
    let (mode, _) = state_row(&pool, &id)
        .await
        .expect("listed classroom is dynamic");
    assert_eq!(mode, "dynamic");

    let other = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![]),
        config(vec![Uuid::new_v4()]),
    );
    let id = start_conversation(&other, &a).await;
    assert!(
        state_row(&pool, &id).await.is_none(),
        "other classrooms keep the legacy rules"
    );
}

#[sqlx::test]
async fn dynamic_reply_streams_reply_field_of_structured_json_and_updates_exploration(
    pool: PgPool,
) {
    let a = actors(&pool).await;
    let mut exploration = first();
    // next_question.text 必須與學生看到的問句完全相同，否則伺服器拒收整批
    exploration["next_question"]["text"] = json!("你為什麼比較偏好拉桿？");
    let body = json!({"reply":"你為什麼比較偏好拉桿？","question_type":"reason","exploration":exploration}).to_string();
    let (head, tail) = body.split_at(body.find("偏好").unwrap());
    let ai = FakeAi::structured(vec![Script::Reply(vec![
        Box::leak(head.to_string().into_boxed_str()),
        Box::leak(tail.to_string().into_boxed_str()),
    ])]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = start_conversation(&app, &a).await;
    let (status, events) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    let shown: String = events
        .iter()
        .filter(|(name, _)| name == "delta")
        .map(|(_, data)| data["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        shown, "你為什麼比較偏好拉桿？",
        "only the reply field reaches the student"
    );

    {
        let schemas = ai.schemas.lock().unwrap();
        assert_eq!(schemas.len(), 1, "dynamic turns use the structured stream");
        let props = schemas[0].schema["properties"].as_object().unwrap();
        assert_eq!(props.keys().next().unwrap(), "reply", "reply streams first");
        assert!(props.contains_key("exploration"));
        assert!(!props.contains_key("answered_dimensions"));
        assert!(
            !props.contains_key("advance"),
            "constant fields stay out of the schema"
        );
        let exploration = schemas[0].schema["properties"]["exploration"]["properties"]
            .as_object()
            .unwrap();
        assert_eq!(
            exploration["events"]["items"]["properties"]["previous_question_id"],
            json!({"anyOf": [{"type": "string"}, {"type": "null"}]}),
            "the model may cite the question it answers"
        );
        let requests = ai.requests.lock().unwrap();
        let system = &requests[0].system;
        assert!(system.contains(socrates_chat_backend::exploration_store::LOCAL_PROMPT_VERSION));
        assert!(
            system.contains("Transport: addc_turn_stream_v2"),
            "{system}"
        );
        assert!(
            !system.contains("<<<META>>>")
                && !system.contains("META_OBJECT_EXAMPLE")
                && !system.contains("emitting META"),
            "the prompt asks for one output format only: {system}"
        );
        assert!(
            !system.contains("v1.24"),
            "legacy two-counterexample prompt is not used"
        );
    }

    let (_, Json(r)) = state_row(&pool, &id).await.unwrap();
    assert_eq!(r.branches.len(), 1, "exploration metadata was applied");
    let (saved, version): (String, String) = sqlx::query_as(
        "SELECT content, rules_version FROM messages WHERE conversation_id=$1 AND role='ai' ORDER BY seq DESC LIMIT 1",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(saved, "你為什麼比較偏好拉桿？");
    assert!(
        version.ends_with("+addc_turn_stream_v2"),
        "streamed replies record their transport: {version}"
    );
}

/// staging 2026-12-10：`reply` 已完整串給學生，產生後面的探索 JSON 時逾時或斷線。
/// 回覆照存、不重試、不回錯誤；探索資料不完整，這回合不更新探索狀態。
#[sqlx::test]
async fn reply_already_shown_survives_a_failure_while_the_exploration_json_streams(pool: PgPool) {
    let a = actors(&pool).await;
    let ai = FakeAi::structured(vec![
        Script::FailAfter(vec![
            r#"{"reply":"你為什麼比較偏好"#,
            r#"拉桿？","question_type":"reason","exploration":{"schema_version":"#,
        ]),
        Script::Reply(vec!["unused"]),
    ]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = start_conversation(&app, &a).await;
    let (status, events) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    assert_eq!(events.last().unwrap().0, "done", "{events:?}");
    assert_eq!(
        ai.request_count(),
        1,
        "a reply the student already read is not regenerated"
    );
    let saved: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id=$1 AND role='ai' ORDER BY seq DESC LIMIT 1",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(saved, "你為什麼比較偏好拉桿？");
    let (_, Json(r)) = state_row(&pool, &id).await.unwrap();
    assert!(
        r.branches.is_empty(),
        "incomplete exploration JSON is not applied"
    );
}

/// 回覆本身還沒結束就中斷：照舊回錯誤、不保存半句話。
#[sqlx::test]
async fn failure_inside_the_reply_field_still_discards_the_partial_reply(pool: PgPool) {
    let a = actors(&pool).await;
    let ai = FakeAi::structured(vec![Script::FailAfter(vec![r#"{"reply":"你為什麼比較"#])]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = start_conversation(&app, &a).await;
    let (_, events) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    assert_eq!(events.unwrap().last().unwrap().0, "error");
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE conversation_id=$1 AND role='ai'")
            .bind(id.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
}

fn delimited_first_reply() -> Script {
    let meta = json!({"question_type":"reason","advance":false,"exploration":first()});
    Script::Reply(vec![Box::leak(
        format!("Why do you prefer it?<<<META>>>{meta}").into_boxed_str(),
    )])
}

#[sqlx::test]
async fn dynamic_schema_rejection_rebuilds_the_delimited_request_and_saves_one_turn(pool: PgPool) {
    use socrates_chat_backend::exploration_store::{LOCAL_PROMPT_VERSION, LOCAL_RULE_VERSION};
    let a = actors(&pool).await;
    let ai = FakeAi::structured(vec![Script::FailStatus(400), delimited_first_reply()]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = start_conversation(&app, &a).await;
    let (status, events) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    assert_eq!(events.last().unwrap().0, "done", "{events:?}");

    assert_eq!(ai.schemas.lock().unwrap().len(), 1);
    {
        let requests = ai.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(
            requests[0]
                .system
                .contains("Transport: addc_turn_stream_v2")
        );
        assert!(!requests[0].system.contains("<<<META>>>"));
        assert!(
            !requests[1]
                .system
                .contains("Transport: addc_turn_stream_v2")
        );
        assert!(requests[1].system.contains("<<<META>>>"));
        for request in requests.iter() {
            assert_eq!(request.system.matches(LOCAL_PROMPT_VERSION).count(), 1);
            assert!(!request.system.contains("LEDGER (data)\n"));
            let last = &request.messages.last().unwrap().content;
            assert!(last.starts_with("I prefer pulling"));
            assert_eq!(last.matches("LEDGER (data)\n").count(), 1);
        }
    }

    let saved: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT role, content, rules_version FROM messages WHERE conversation_id=$1 ORDER BY seq",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].0, "student");
    assert_eq!(saved[0].1, "I prefer pulling");
    assert_eq!(saved[1].0, "ai");
    assert_eq!(saved[1].1, "Why do you prefer it?");
    assert_eq!(saved[1].2.as_deref(), Some(LOCAL_RULE_VERSION));
    let (_, Json(r)) = state_row(&pool, &id).await.unwrap();
    assert_eq!(r.revision, 1);
    assert_eq!(r.branches.len(), 1);
}

#[sqlx::test]
async fn provider_without_structured_output_still_runs_dynamic_mode_with_delimiters(pool: PgPool) {
    let a = actors(&pool).await;
    let ai = FakeAi::with(vec![delimited_first_reply()]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = start_conversation(&app, &a).await;
    let (status, events) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    assert_eq!(events.last().unwrap().0, "done", "{events:?}");
    assert!(ai.schemas.lock().unwrap().is_empty());
    let (_, Json(r)) = state_row(&pool, &id).await.unwrap();
    assert_eq!(r.branches.len(), 1);
}

#[test]
fn classroom_list_parses_uuids_and_rejects_garbage() {
    use socrates_chat_backend::config::parse_classroom_list;
    let id = Uuid::new_v4();
    assert_eq!(parse_classroom_list("").unwrap(), Vec::<Uuid>::new());
    assert_eq!(parse_classroom_list(&format!(" {id} ,")).unwrap(), vec![id]);
    assert!(parse_classroom_list("not-a-uuid").is_err());
}

/// staging 回報（2026-12-09）：預設參數下，以本回合事件支持的 RESOLVE 一律被拒（unsupported_evidence_link），
/// 待釐清項目解不掉。開研究參數後同一批要被接受，提示也要帶上完整的證據更新規則。
#[sqlx::test]
async fn research_parameters_let_staging_classrooms_resolve_debts_with_evidence(pool: PgPool) {
    let a = actors(&pool).await;
    for validated in [false, true] {
        let first_turn = format!(
            "Why do you prefer it?<<<META>>>{}",
            json!({"question_type":"reason","exploration":first()})
        );
        let mut second = batch();
        second["events"] = json!([{"branch":"B1","kind":"NEW_REASON","proposition":"Saving more lives","evidence":"saves five lives","previous_question_id":null}]);
        second["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"saves five lives","supporting_event":"event:0","resolution_reason":"Gave a reason"}]);
        second["progress_class"] = json!("NEW_REASON");
        let second_turn = format!(
            "I see, saving lives matters to you.<<<META>>>{}",
            json!({"question_type":"reason","exploration":second})
        );
        let ai = FakeAi::with(vec![
            Script::Reply(vec![Box::leak(first_turn.into_boxed_str())]),
            Script::Reply(vec![Box::leak(second_turn.into_boxed_str())]),
        ]);
        let mut c = config(vec![a.classroom.parse().unwrap()]);
        c.exploration_parameters.validated_evidence_updates = validated;
        c.exploration_parameters.version = format!("synthetic-validated-{validated}");
        let app = test_app_with_config(pool.clone(), ai.clone(), c);
        let id = start_conversation(&app, &a).await;
        let (status, _) = student_says_events(&app, &a, &id, "I prefer pulling").await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = student_says_events(&app, &a, &id, "Because it saves five lives").await;
        assert_eq!(status, StatusCode::OK);

        let (accepted, reason): (bool, String) = sqlx::query_as(
            "SELECT accepted, reason FROM exploration_evaluations WHERE conversation_id=$1 ORDER BY revision DESC LIMIT 1",
        )
        .bind(id.parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
        let (_, Json(r)) = state_row(&pool, &id).await.unwrap();
        let open = r.debts.iter().filter(|d| d.status == "open").count();
        let system = ai.requests.lock().unwrap()[1].system.clone();
        if validated {
            assert!(accepted, "evidence-linked RESOLVE is accepted: {reason}");
            assert_eq!(open, 0, "the reason debt is resolved");
            assert!(system.contains("Evidence updates:"), "full local prompt");
        } else {
            assert!(!accepted);
            assert_eq!(reason, "unsupported_evidence_link");
            assert_eq!(open, 1);
            assert!(!system.contains("Evidence updates:"));
        }
        // 每位學生在每個活動題目只能開一場，下一輪前刪掉這一場
        sqlx::query("DELETE FROM conversations WHERE id=$1")
            .bind(id.parse::<Uuid>().unwrap())
            .execute(&pool)
            .await
            .unwrap();
    }
}

/// 學生要求結束整個討論時的一回合：AI 回覆 `reply`、題型 `question_type`，分析標 `engagement: end`、不再提問。
async fn stop_request_turn(pool: &PgPool, reply: &str, question_type: &str) -> (String, Value) {
    let a = actors(pool).await;
    let mut exploration = batch();
    exploration["engagement"] = json!("end");
    exploration["current_topic_status"] = json!("open");
    let body =
        json!({"reply":reply,"question_type":question_type,"exploration":exploration}).to_string();
    let ai = FakeAi::structured(vec![Script::Reply(vec![Box::leak(body.into_boxed_str())])]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = start_conversation(&app, &a).await;
    let (status, events) = student_says_events(&app, &a, &id, "我想結束這次討論了").await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    let (name, done) = events.last().unwrap().clone();
    assert_eq!(name, "done", "{events:?}");
    {
        let requests = ai.requests.lock().unwrap();
        assert!(
            requests[0]
                .messages
                .last()
                .unwrap()
                .content
                .contains("「結束討論」"),
            "the dynamic prompt tells the AI to point at the end button"
        );
    }
    let res = send(
        &app,
        json_req(
            "GET",
            &format!("/api/conversations/{id}"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let detail = json_body(res).await;
    assert_eq!(
        detail["suggest_end"], done["suggest_end"],
        "a reloaded conversation shows the same end suggestion"
    );
    (id, done)
}

async fn stored_question_type(pool: &PgPool, id: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT question_type FROM messages WHERE conversation_id=$1 AND role='ai' ORDER BY seq DESC LIMIT 1",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_one(pool)
    .await
    .unwrap()
}

/// staging 2026-12-09～10：學生要求結束的 21 個動態回合裡，9 個 AI 道別了卻沒標 `wrap_up`，畫面沒有結束按鈕
/// （2026-12-08 修過的同一個問題）。學生要求結束、AI 沒再提問時，這則回覆就是道別，一定給結束按鈕；對話不自動結束。
#[sqlx::test]
async fn a_stop_request_answered_without_a_question_shows_the_end_button(pool: PgPool) {
    let (id, done) = stop_request_turn(
        &pool,
        "好的，謝謝你今天的分享。想結束時請按「結束討論」。",
        "reason",
    )
    .await;
    assert_eq!(done["suggest_end"], json!(true), "{done}");
    assert_eq!(done["ended"], json!(false), "the student still ends it");
    assert_eq!(done["question_type"], json!("wrap_up"));
    assert_eq!(
        stored_question_type(&pool, &id).await.as_deref(),
        Some("wrap_up")
    );
}

#[sqlx::test]
async fn a_stop_request_answered_with_a_question_keeps_its_type(pool: PgPool) {
    let (id, done) = stop_request_turn(&pool, "結束之前，你最想留下哪個理由？", "reason").await;
    assert_eq!(done["suggest_end"], json!(false), "{done}");
    assert_eq!(
        stored_question_type(&pool, &id).await.as_deref(),
        Some("reason")
    );
}

fn dynamic_all_config() -> socrates_chat_backend::config::Config {
    let mut c = test_config();
    c.exploration_dynamic_all = true;
    c
}

/// 個人練習（沒有教室）的對話，與 `start_conversation` 相同方式建立但不指定活動。
/// 題目用 `seed_topic` 直接寫入。
async fn personal_practice_conversation(app: &axum::Router, a: &Actors) -> String {
    let topic = seed_topic("說謊可以嗎").await;
    let res = send(
        app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": topic})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

/// `EXPLORATION_DYNAMIC_ALL=true`：不限教室，個人練習的新對話也走動態維度。
#[sqlx::test]
async fn dynamic_all_makes_every_new_conversation_dynamic_including_personal_practice(
    pool: PgPool,
) {
    let a = actors(&pool).await;
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), dynamic_all_config());
    let in_classroom = start_conversation(&app, &a).await;
    let (mode, _) = state_row(&pool, &in_classroom)
        .await
        .expect("classroom conversation is dynamic");
    assert_eq!(mode, "dynamic");
    let personal = personal_practice_conversation(&app, &a).await;
    let (mode, _) = state_row(&pool, &personal)
        .await
        .expect("personal practice is dynamic too");
    assert_eq!(mode, "dynamic");
}

/// 動態個人練習的一回合能正常串流，並更新探索狀態。
#[sqlx::test]
async fn dynamic_all_personal_practice_turn_streams_and_updates_exploration(pool: PgPool) {
    let a = actors(&pool).await;
    let mut exploration = first();
    exploration["next_question"]["text"] = json!("你為什麼比較偏好拉桿？");
    let body = json!({"reply":"你為什麼比較偏好拉桿？","question_type":"reason","exploration":exploration}).to_string();
    let ai = FakeAi::structured(vec![Script::Reply(vec![Box::leak(body.into_boxed_str())])]);
    let app = test_app_with_config(pool.clone(), ai, dynamic_all_config());
    let personal = personal_practice_conversation(&app, &a).await;
    let (status, events) = student_says_events(&app, &a, &personal, "I prefer pulling").await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    assert_eq!(events.last().unwrap().0, "done", "{events:?}");
    let (_, Json(r)) = state_row(&pool, &personal).await.expect("dynamic state");
    assert_eq!(r.branches.len(), 1, "exploration metadata was applied");
}

/// 關閉時個人練習維持原規則：沒有探索狀態。
#[sqlx::test]
async fn personal_practice_stays_legacy_without_dynamic_all(pool: PgPool) {
    let a = actors(&pool).await;
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![]),
        config(vec![Uuid::new_v4()]),
    );
    let personal = personal_practice_conversation(&app, &a).await;
    assert!(state_row(&pool, &personal).await.is_none());
}

/// 建立有引導問題的題目與活動，開一場動態維度對話，回傳對話 ID。
/// 題目由另一個 app 建立，背景產生題目維度的 AI 呼叫才不會用掉 `app` 的劇本。
async fn conversation_with_questions(
    pool: &PgPool,
    app: &axum::Router,
    a: &Actors,
    questions: Value,
) -> String {
    let setup = test_app(pool.clone());
    let res = send(
        &setup,
        json_req(
            "POST",
            "/api/topics",
            Some(&a.teacher),
            Some(json!({"title": "自由意志", "guiding_questions": questions})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let topic = json_body(res).await["id"].as_str().unwrap().to_owned();
    let activity = publish_activity(&setup, a, "活動", &topic).await;
    start_from_activity(app, &a.student, &activity).await
}

/// 開場白只在畫面上，不在訊息紀錄裡；AI 要從系統提示知道學生正在回答哪一題，而且只有那一題。
#[sqlx::test]
async fn the_opening_question_on_screen_reaches_the_model_every_turn(pool: PgPool) {
    let a = actors(&pool).await;
    let reply = |text: &str| {
        json!({"reply":text,"question_type":"reason","exploration":batch()}).to_string()
    };
    let ai = FakeAi::structured(vec![
        Script::Reply(vec![Box::leak(reply("為什麼？").into_boxed_str())]),
        Script::Reply(vec![Box::leak(reply("怎麼說？").into_boxed_str())]),
    ]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let questions = [
        "第一個引導問題？",
        "第二個引導問題？",
        "第三個「引導」問題？",
    ];
    let id = conversation_with_questions(&pool, &app, &a, json!(questions)).await;
    for text in ["我覺得不算", "因為是習慣"] {
        let (status, _) = student_says_events(&app, &a, &id, text).await;
        assert_eq!(status, StatusCode::OK);
    }

    let shown = opening::pick(id.parse().unwrap(), &questions.map(String::from))
        .unwrap()
        .to_owned();
    {
        let requests = ai.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        for request in requests.iter() {
            assert!(request.system.contains("OPENING QUESTION"));
            for question in questions {
                assert_eq!(
                    request.system.contains(question),
                    question == shown,
                    "only the question on screen is described as asked: {question}"
                );
            }
            assert_eq!(
                request.messages[0].role,
                socrates_chat_backend::ai::ChatRole::User,
                "the opening stays out of the transcript"
            );
        }
        // 只回「不行」時，模型會去懷疑題目的前提或反問「不行」指什麼；第一回合在學生訊息後面再提醒一次
        let reminder = opening::FIRST_ANSWER_REMINDER;
        let last = |i: usize| requests[i].messages.last().unwrap().content.as_str();
        assert!(last(0).starts_with("我覺得不算") && last(0).contains(reminder));
        // 短回答又沒有理由：引用學生的話，問他自己的理由，不提示任何理由；已經有理由就直接說故事
        for rule in [
            "Do not rephrase their answer",
            "after a blank line",
            "Suggest no reason, not even one other people give",
            "do not ask only \"why?\"",
            "at most about 40 Chinese characters",
            "If it already gives a reason or a condition, tell a story",
        ] {
            assert!(last(0).contains(rule), "{rule}");
        }
        assert!(
            requests[1]
                .messages
                .iter()
                .all(|m| !m.content.contains(reminder)),
            "later turns answer the AI's own question, not the opening one"
        );
        assert_eq!(
            requests[0].system, requests[1].system,
            "the system prompt stays identical so providers can cache it"
        );
    }
    let versions: Vec<String> = sqlx::query_scalar(
        "SELECT rules_version FROM messages WHERE conversation_id=$1 AND role='ai' ORDER BY seq",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        versions
            .iter()
            .all(|v| v.ends_with("+opening-question-v10")),
        "{versions:?}"
    );
}

/// 沒有引導問題的題目：AI 只依標題，提示與版本都不提開場白。
#[sqlx::test]
async fn topics_without_guiding_questions_add_no_opening_note(pool: PgPool) {
    let a = actors(&pool).await;
    let body = json!({"reply":"為什麼？","question_type":"reason","exploration":batch()});
    let ai = FakeAi::structured(vec![Script::Reply(vec![Box::leak(
        body.to_string().into_boxed_str(),
    )])]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = conversation_with_questions(&pool, &app, &a, json!([])).await;
    let (status, _) = student_says_events(&app, &a, &id, "我覺得不算").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !ai.requests.lock().unwrap()[0]
            .system
            .contains("OPENING QUESTION")
    );
    let version: String = sqlx::query_scalar(
        "SELECT rules_version FROM messages WHERE conversation_id=$1 AND role='ai'",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!version.contains("opening-question"), "{version}");
}

/// v2 以前的提示建立的對話照原文字，不加開場白說明。
#[sqlx::test]
async fn older_prompt_versions_keep_their_text_without_the_opening_note(pool: PgPool) {
    let a = actors(&pool).await;
    let body = json!({"reply":"為什麼？","question_type":"reason","exploration":batch()});
    let ai = FakeAi::structured(vec![Script::Reply(vec![Box::leak(
        body.to_string().into_boxed_str(),
    )])]);
    let app = test_app_with_config(
        pool.clone(),
        ai.clone(),
        config(vec![a.classroom.parse().unwrap()]),
    );
    let id = conversation_with_questions(&pool, &app, &a, json!(["第一個引導問題？"])).await;
    sqlx::query("UPDATE exploration_states SET prompt_version=$2 WHERE conversation_id=$1")
        .bind(id.parse::<Uuid>().unwrap())
        .bind(socrates_chat_backend::exploration_store::SOCRATIC_V2_LOCAL_PROMPT_VERSION)
        .execute(&pool)
        .await
        .unwrap();
    let (status, _) = student_says_events(&app, &a, &id, "我覺得不算").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !ai.requests.lock().unwrap()[0]
            .system
            .contains("OPENING QUESTION")
    );
}
