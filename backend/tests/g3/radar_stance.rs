use crate::common;

use axum::http::StatusCode;
use common::{Script::Reply, *};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn enable(pool: &PgPool, conversation: &str) {
    let dimensions: Vec<_> = (1..=6).map(|n| json!({
        "id": format!("d{n}"),
        "name": {"zh_tw": format!("立場{n}"), "en": format!("Position {n}"), "es": format!("Postura {n}")},
        "description": {"zh_tw":"贊成或反對", "en":"Agree or disagree", "es":"Acuerdo o desacuerdo"},
        "rubric": ["強烈反對", "稍微反對", "無感", "稍微贊成", "強烈贊成"]
    })).collect();
    sqlx::query("UPDATE topics SET radar_scale='stance', dimensions=$2, dimensions_prompt_version='topic-stance-dimensions-v1', dimensions_language='zh-TW' WHERE id=(SELECT topic_id FROM conversations WHERE id=$1)")
        .bind(conversation.parse::<Uuid>().unwrap()).bind(sqlx::types::Json(dimensions)).execute(pool).await.unwrap();
    sqlx::query("UPDATE conversations SET dimension_rules=true WHERE id=$1")
        .bind(conversation.parse::<Uuid>().unwrap())
        .execute(pool)
        .await
        .unwrap();
}

async fn say(app: &axum::Router, actors: &Actors, conversation: &str) -> Vec<(String, Value)> {
    let response = send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conversation}/messages"),
            Some(&actors.student),
            Some(json!({"content":"我認為如此，因為這是我的理由。"})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    parse_sse(&text_body(response).await)
}

#[sqlx::test]
async fn new_rules_neither_force_closure_at_old_limit_nor_trust_unasked_dimensions(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![
        r#"為什麼？<<<META>>>{"question_type":"reason","advance":false,"answered_dimensions":["d1","d2","d3","d4","d5","d6"],"question_dimensions":["d1"],"response_kind":"answered"}"#,
    ])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    sqlx::query("UPDATE conversations SET turn_count=25 WHERE id=$1")
        .bind(conversation.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let events = say(&app, &actors, &conversation).await;
    assert_eq!(events[0].1["auto_ended"], false);
    let (status, covered): (String, Vec<String>) =
        sqlx::query_as("SELECT status, covered_dimensions FROM conversations WHERE id=$1")
            .bind(conversation.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "active");
    assert!(covered.is_empty());
    let request = ai.requests.lock().unwrap()[0].clone();
    assert!(request.system.contains("d6"));
    assert!(!request.system.contains("第 15 回合"));
    let last = &request.messages.last().unwrap().content;
    assert!(last.starts_with("我認為如此，因為這是我的理由。"), "{last}");
    assert!(!last.contains("wrap_up"), "{last}");
    assert!(last.contains("Format reminder"), "{last}");
}

#[sqlx::test]
async fn offense_and_off_topic_do_not_complete_a_dimension_but_indifference_does(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![
            r#"你怎麼看？<<<META>>>{"question_type":"reason","question_dimensions":["d1"]}"#,
        ]),
        Reply(vec![
            r#"換個情境，你怎麼看？<<<META>>>{"question_type":"reason","answered_dimensions":["d1"],"question_dimensions":["d1"],"response_kind":"offended"}"#,
        ]),
        Reply(vec![
            r#"回到這個情境，你怎麼看？<<<META>>>{"question_type":"reason","answered_dimensions":["d1"],"question_dimensions":["d1"],"response_kind":"off_topic"}"#,
        ]),
        Reply(vec![
            r#"那另一個角度呢？<<<META>>>{"question_type":"reason","answered_dimensions":["d1"],"question_dimensions":["d2"],"response_kind":"indifferent"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    for expected in [vec![], vec![], vec![], vec!["d1".to_owned()]] {
        say(&app, &actors, &conversation).await;
        let covered: Vec<String> =
            sqlx::query_scalar("SELECT covered_dimensions FROM conversations WHERE id=$1")
                .bind(conversation.parse::<Uuid>().unwrap())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(covered, expected);
    }
}

#[sqlx::test]
async fn convergence_waits_for_all_six_responses_and_then_ends(pool: PgPool) {
    let replies: Vec<&'static str> = (0..=6)
        .map(|n| {
            let meta = json!({
                "question_type": if n == 6 { "wrap_up" } else { "perspective" },
                "advance": true,
                "answered_dimensions": if n == 0 { vec![] } else { vec![format!("d{n}")] },
                "question_dimensions": if n == 6 { vec![] } else { vec![format!("d{}", n+1)] },
                "response_kind":"answered"
            });
            &*Box::leak(format!("我們看看這個角度。<<<META>>>{meta}").into_boxed_str())
        })
        .collect();
    let ai = FakeAi::with(replies.into_iter().map(|s| Reply(vec![s])).collect());
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    sqlx::query("UPDATE conversations SET stage=3 WHERE id=$1")
        .bind(conversation.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    for n in 0..=6 {
        let events = say(&app, &actors, &conversation).await;
        let done = events.iter().find(|(event, _)| event == "done").unwrap();
        assert_eq!(done.1["ended"], n == 6);
        // 第 0 回合就已收斂，但六維還沒問完前不催學生結束（staging 2026-12-08 認真組第 3、4 回合就跳出提示）
        assert_eq!(done.1["suggest_end"], n == 6, "turn {n}");
    }
}

async fn detail(app: &axum::Router, actors: &Actors, conversation: &str) -> Value {
    json_body(
        send(
            app,
            get(
                &format!("/api/conversations/{conversation}"),
                Some(&actors.student),
            ),
        )
        .await,
    )
    .await
}

async fn covered(pool: &PgPool, conversation: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT covered_dimensions FROM conversations WHERE id=$1")
        .bind(conversation.parse::<Uuid>().unwrap())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// 收斂但六維未覆蓋時不建議結束；覆蓋補齊後，重新載入的詳情與 `done` 一樣建議結束。
#[sqlx::test]
async fn the_end_suggestion_waits_for_full_coverage_and_survives_a_reload(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![
            r#"那最後一個角度呢？<<<META>>>{"question_type":"perspective","advance":false,"answered_dimensions":[],"question_dimensions":["d6"],"response_kind":"answered"}"#,
        ]),
        Reply(vec![
            r#"你把六個面向都想過了。<<<META>>>{"question_type":"perspective","advance":false,"answered_dimensions":["d6"],"question_dimensions":[],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    sqlx::query("UPDATE conversations SET stage=3, converge_ready=true, covered_dimensions=ARRAY['d1','d2','d3','d4','d5'] WHERE id=$1")
        .bind(conversation.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    for expected in [false, true] {
        let events = say(&app, &actors, &conversation).await;
        let done = events.iter().find(|(event, _)| event == "done").unwrap();
        assert_eq!(done.1["suggest_end"], expected, "{done:?}");
        assert_eq!(done.1["ended"], false);
        let reloaded = detail(&app, &actors, &conversation).await;
        assert_eq!(reloaded["suggest_end"], expected, "{reloaded}");
        assert_eq!(reloaded["converge_ready"], true);
    }
}

/// 回歸（staging 2026-12-08 敷衍 C）：學生要求提早結束，AI 道別（`wrap_up`、不提問），但收尾條件未達，
/// 對話沒有結束，畫面也沒有結束按鈕。AI 道別後要建議學生自己結束。
#[sqlx::test]
async fn a_farewell_before_the_closing_conditions_suggests_ending(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![
            r#"好的，謝謝你今天的分享，你隨時可以按「結束討論」。<<<META>>>{"question_type":"wrap_up","advance":false,"answered_dimensions":[],"question_dimensions":[],"response_kind":"unclear"}"#,
        ]),
        Reply(vec![
            r#"在結束之前，你最在意的是哪一點？<<<META>>>{"question_type":"wrap_up","advance":false,"answered_dimensions":[],"question_dimensions":["d1"],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    for expected in [true, false] {
        let events = say(&app, &actors, &conversation).await;
        let done = events.iter().find(|(event, _)| event == "done").unwrap();
        assert_eq!(done.1["ended"], false, "條件未達不自動結束");
        assert_eq!(done.1["suggest_end"], expected, "{done:?}");
        let reloaded = detail(&app, &actors, &conversation).await;
        assert_eq!(reloaded["status"], "active");
        assert_eq!(reloaded["suggest_end"], expected, "{reloaded}");
    }
}

/// 回歸（staging 2026-12-08 認真 B）：維度問過、學生當下談別的，幾回合後才回答，原本不算覆蓋（只看上一則問的維度），
/// AI 一直繞回同一個問題。問過的維度後來被回答就算一輪追問與回應；從沒問過的維度仍不算。
#[sqlx::test]
async fn a_late_answer_to_a_dimension_asked_earlier_still_covers_it(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![
            r#"你怎麼看？<<<META>>>{"question_type":"reason","answered_dimensions":[],"question_dimensions":["d1"],"response_kind":"answered"}"#,
        ]),
        Reply(vec![
            r#"那另一個情境呢？<<<META>>>{"question_type":"perspective","answered_dimensions":[],"question_dimensions":["d2"],"response_kind":"answered"}"#,
        ]),
        Reply(vec![
            r#"你回到了第一個問題。<<<META>>>{"question_type":"perspective","answered_dimensions":["d1","d5"],"question_dimensions":["d3"],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    for expected in [vec![], vec![], vec!["d1".to_owned()]] {
        say(&app, &actors, &conversation).await;
        assert_eq!(covered(&pool, &conversation).await, expected);
    }
}

/// 回歸（staging d05d6e43）：模型把仍以問句結尾的訊息標成 `wrap_up`，程式只看標籤就結束對話，
/// 前端跳轉到結論。收尾訊息不得是問句：以問號結尾的 `wrap_up` 不結束對話，下一則真正的收尾才結束。
#[sqlx::test]
async fn a_wrap_up_that_still_asks_a_question_does_not_end_the_conversation(pool: PgPool) {
    let replies: Vec<&'static str> = (0..=7)
        .map(|n| {
            let meta = json!({
                "question_type": if n >= 6 { "wrap_up" } else { "perspective" },
                "advance": true,
                "answered_dimensions": if n == 0 { vec![] } else { vec![format!("d{}", n.min(6))] },
                "question_dimensions": if n >= 6 { vec![] } else { vec![format!("d{}", n+1)] },
                "response_kind":"answered"
            });
            let text = match n {
                6 => "謝謝你的思考。你覺得這樣的立場還有需要補充的地方嗎？",
                7 => "謝謝你的思考，討論到此結束。",
                _ => "我們看看這個角度。",
            };
            &*Box::leak(format!("{text}<<<META>>>{meta}").into_boxed_str())
        })
        .collect();
    let ai = FakeAi::with(replies.into_iter().map(|s| Reply(vec![s])).collect());
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    sqlx::query("UPDATE conversations SET stage=3 WHERE id=$1")
        .bind(conversation.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let mut ended = Vec::new();
    for _ in 0..=7 {
        let events = say(&app, &actors, &conversation).await;
        let done = events.iter().find(|(event, _)| event == "done").unwrap();
        ended.push(done.1["ended"].clone());
    }
    assert_eq!(
        ended,
        [false, false, false, false, false, false, false, true],
        "第 7 則（以問號結尾的 wrap_up）不能結束，第 8 則真正的收尾才結束"
    );
}

#[test]
fn signed_partial_scores_distinguish_unknown_from_indifference_and_preserve_legacy() {
    use socrates_chat_backend::{
        radar::scoring::{Rejected, parse_scores},
        radar::store::Rubric,
    };
    let rubric = Rubric::stance((1..=6).map(|n| format!("d{n}")).collect());
    let scores = parse_scores(
        r#"{"d1":-2,"d2":-1,"d3":0,"d4":1,"d5":2,"d6":null}"#,
        &rubric,
    )
    .unwrap();
    assert_eq!(scores.len(), 5);
    assert_eq!(scores["d1"], -2);
    assert_eq!(scores["d3"], 0);
    assert!(!scores.contains_key("d6"));
    assert!(parse_scores("{}", &rubric).unwrap().is_empty());
    for raw in [
        r#"{"d1":3}"#,
        r#"{"d1":-3}"#,
        r#"{"d1":2.0}"#,
        r#"{"d1":true}"#,
        r#"{"d7":null}"#,
        r#"{"d1":null,"d1":0}"#,
    ] {
        assert!(parse_scores(raw, &rubric).is_err(), "{raw}");
    }
    assert_eq!(
        parse_scores(
            r#"{"d1":-1,"d2":0,"d3":0,"d4":0,"d5":0,"d6":0}"#,
            &Rubric::standard()
        ),
        Err(Rejected::NotAnInteger)
    );
}

#[sqlx::test]
async fn manual_end_preserves_summary_and_returns_signed_partial_radar(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![r#"{"stance":"合成立場","reasons":"合成理由"}"#]),
        Reply(vec![
            r#"{"d1":-2,"d2":0,"d3":1,"d4":null,"d5":2,"d6":null}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    seed_student_message(&pool, &conversation, "我反對第一點，但不在乎第二點。").await;
    let response = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conversation}/end"),
            Some(&actors.student),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(
        settled_summary(&app, &actors.student, &conversation).await["status"],
        "ready"
    );
    let path = format!("/api/conversations/{conversation}/radar");
    let mut result = Value::Null;
    for _ in 0..200 {
        result = json_body(send(&app, get(&path, Some(&actors.student))).await).await;
        if result["status"] == "ready" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert_eq!(result["status"], "ready", "{result}");
    assert_eq!(result["scale"], "stance");
    assert_eq!(result["scores"], json!({"d1":-2,"d2":0,"d3":1,"d5":2}));
    assert_eq!(result["rules_version"], "radar-stance-v3");
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(&actors.teacher), StatusCode::FORBIDDEN),
        (Some(&actors.admin), StatusCode::FORBIDDEN),
        (Some(&actors.outsider), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            send(&app, get(&path, cookie.map(String::as_str)))
                .await
                .status(),
            status
        );
    }
    let request = &ai.requests.lock().unwrap()[1];
    assert!(request.system.contains("Lack of evidence is NOT 0"));
    let input: Value = serde_json::from_str(&request.messages[0].content).unwrap();
    assert!(input["dimensions"][0]["rubric"].get("-2").is_some());
    assert!(input["dimensions"][0]["rubric"].get("5").is_none());
}

#[sqlx::test]
async fn missing_topic_dimensions_waive_coverage_but_coverage_alone_does_not_end(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![
            r#"再看看？<<<META>>>{"question_type":"wrap_up","advance":false}"#,
        ]),
        Reply(vec![
            r#"討論結束。<<<META>>>{"question_type":"wrap_up","advance":true}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    sqlx::query("UPDATE conversations SET stage=3, covered_dimensions=ARRAY['d1','d2','d3','d4','d5','d6'] WHERE id=$1")
        .bind(conversation.parse::<Uuid>().unwrap()).execute(&pool).await.unwrap();
    let events = say(&app, &actors, &conversation).await;
    assert_eq!(events.last().unwrap().1["ended"], false);
    sqlx::query("UPDATE topics SET dimensions=NULL, dimensions_prompt_version=NULL, dimensions_language=NULL WHERE id=(SELECT topic_id FROM conversations WHERE id=$1)")
        .bind(conversation.parse::<Uuid>().unwrap()).execute(&pool).await.unwrap();
    let events = say(&app, &actors, &conversation).await;
    assert_eq!(events.last().unwrap().1["ended"], true);
}

#[sqlx::test]
async fn only_new_topic_creation_enables_the_new_rules(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let old = start_conversation(&app, &actors).await;
    let id = create_topic(&app, &actors, "新的合成立場題目").await;
    let response = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&actors.student),
            Some(json!({"topic_id":id})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let new = json_body(response).await["id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let new_rules: bool =
        sqlx::query_scalar("SELECT dimension_rules FROM conversations WHERE id=$1")
            .bind(new)
            .fetch_one(&pool)
            .await
            .unwrap();
    let old_rules: bool =
        sqlx::query_scalar("SELECT dimension_rules FROM conversations WHERE id=$1")
            .bind(old.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(new_rules);
    assert!(!old_rules);
}

#[sqlx::test]
async fn answering_an_interrupted_voice_question_still_counts_as_covering_its_dimension(
    pool: PgPool,
) {
    answer_after_voice_reply_heard(pool, 1).await;
}

#[sqlx::test]
async fn answering_a_voice_question_that_was_never_heard_still_counts_as_covering_its_dimension(
    pool: PgPool,
) {
    answer_after_voice_reply_heard(pool, 0).await;
}

/// 前端文字已完整顯示，學生看得到問題；語音被打斷（或一個字都沒聽到）不能讓學生的回答作廢。
async fn answer_after_voice_reply_heard(pool: PgPool, heard_chars: i32) {
    let ai = FakeAi::with(vec![
        Reply(vec![
            r#"我明白你的理由，那你贊成公開理由嗎？<<<META>>>{"question_type":"perspective","question_dimensions":["d1"]}"#,
        ]),
        Reply(vec![
            r#"你怎麼看？<<<META>>>{"question_type":"perspective","question_dimensions":["d1"],"answered_dimensions":["d1"],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    say(&app, &actors, &conversation).await;
    sqlx::query("UPDATE messages SET heard_chars=$2 WHERE conversation_id=$1 AND role='ai'")
        .bind(conversation.parse::<Uuid>().unwrap())
        .bind(heard_chars)
        .execute(&pool)
        .await
        .unwrap();
    say(&app, &actors, &conversation).await;
    let covered: Vec<String> =
        sqlx::query_scalar("SELECT covered_dimensions FROM conversations WHERE id=$1")
            .bind(conversation.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(covered, vec!["d1".to_string()]);
}

/// 2026-12-05 staging 實測（gpt-5.4-mini）：約四分之一的回覆只有正文、完全沒寫分隔標記（日誌 shape=no_delimiter），
/// 歷史裡的 AI 訊息都不含 META，模型會照著歷史不寫。這個測試固定「漏寫時」的現況：學生仍看到完整正文，
/// 回覆照常存檔，但這一回合不留題型與提問維度，階段與覆蓋也不動。
#[sqlx::test]
async fn a_reply_without_meta_streams_in_full_and_records_no_question_dimensions(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![
        "你把標準說得很務實，",
        "那只是潤飾文字呢？",
    ])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    let events = say(&app, &actors, &conversation).await;

    let shown: String = events
        .iter()
        .filter(|(name, _)| name == "delta")
        .map(|(_, data)| data["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(shown, "你把標準說得很務實，那只是潤飾文字呢？");
    assert!(events.iter().any(|(name, _)| name == "done"));
    assert!(!events.iter().any(|(name, _)| name == "error"));

    let (content, question_type, dimensions): (String, Option<String>, Vec<String>) = sqlx::query_as(
        "SELECT content, question_type, question_dimensions FROM messages WHERE conversation_id=$1 AND role='ai'",
    )
    .bind(conversation.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(content, "你把標準說得很務實，那只是潤飾文字呢？");
    assert_eq!(question_type, None);
    assert!(dimensions.is_empty());
    let (stage, covered): (i16, Vec<String>) =
        sqlx::query_as("SELECT stage, covered_dimensions FROM conversations WHERE id=$1")
            .bind(conversation.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stage, 1);
    assert!(covered.is_empty());
}

/// 接上一個測試的後果，也是 2026-12-05 那場對話鬼打牆的另一條路：漏寫 META 的那題沒有記錄問了哪個維度，
/// 學生下一則就算答得很好，模型標了 answered 也補不進覆蓋；而且給模型的 previous_question_dimensions 是空的，
/// 模型沒有依據。目前的行為先固定下來，補救（例如缺 META 時補要一次）做了之後這個測試要跟著改。
#[sqlx::test]
async fn an_answer_to_a_question_whose_reply_lacked_meta_cannot_cover_a_dimension(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec!["那你贊成公開理由嗎？"]),
        Reply(vec![
            r#"你怎麼看？<<<META>>>{"question_type":"perspective","question_dimensions":["d2"],"answered_dimensions":["d1"],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    say(&app, &actors, &conversation).await;
    say(&app, &actors, &conversation).await;

    let covered: Vec<String> =
        sqlx::query_scalar("SELECT covered_dimensions FROM conversations WHERE id=$1")
            .bind(conversation.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(covered.is_empty());
    let requests = ai.requests.lock().unwrap();
    assert!(
        requests[1]
            .messages
            .last()
            .unwrap()
            .content
            .contains(r#""previous_question_dimensions":[]"#),
        "{:?}",
        requests[1].messages.last()
    );
    assert_eq!(
        requests[0].system, requests[1].system,
        "每回合的狀態都在提醒裡，系統提示不變才快取得到"
    );
    let last = requests[1].messages.last().unwrap();
    assert!(
        last.content.contains("<<<META>>>"),
        "每回合都要在最後一則學生訊息後重複 META 格式要求：{}",
        last.content
    );
}

/// 供應商支援結構化輸出時，格式由 API 保證：每一回合都帶題型與提問維度，不會像上面那樣漏掉。
const STRUCTURED_ASKING_D1: [&str; 2] = [
    r#"{"reply":"你把標準"#,
    r#"說得很務實，那只是潤飾呢？","question_type":"clarify","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":["d1"],"response_kind":"answered"}"#,
];

#[sqlx::test]
async fn a_structured_reply_streams_only_the_reply_text_and_records_every_meta_field(pool: PgPool) {
    let ai = FakeAi::structured(vec![Reply(STRUCTURED_ASKING_D1.to_vec())]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    let events = say(&app, &actors, &conversation).await;

    let shown: String = events
        .iter()
        .filter(|(name, _)| name == "delta")
        .map(|(_, data)| data["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(shown, "你把標準說得很務實，那只是潤飾呢？");
    assert!(!shown.contains('{') && !shown.contains("question_type"));
    assert!(events.iter().any(|(name, _)| name == "done"));

    let (content, question_type, dimensions, version): (String, Option<String>, Vec<String>, String) =
        sqlx::query_as(
            "SELECT content, question_type, question_dimensions, rules_version FROM messages WHERE conversation_id=$1 AND role='ai'",
        )
        .bind(conversation.parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(content, "你把標準說得很務實，那只是潤飾呢？");
    assert_eq!(question_type.as_deref(), Some("clarify"));
    assert_eq!(dimensions, vec!["d1".to_string()]);
    assert_eq!(version, "dialogue-dimensions-v26");

    let schemas = ai.schemas.lock().unwrap();
    assert_eq!(schemas.len(), 1);
    assert_eq!(schemas[0].name, "socrates_turn");
    assert_eq!(schemas[0].schema["properties"]["reply"]["type"], "string");
    let requests = ai.requests.lock().unwrap();
    assert!(
        !requests[0].system.contains("<<<META>>>"),
        "結構化輸出的提示不該再要求分隔標記"
    );
    assert!(
        !requests[0]
            .messages
            .last()
            .unwrap()
            .content
            .contains("Format reminder"),
        "格式由 schema 保證，不必每回合提醒"
    );
}

#[sqlx::test]
async fn an_answer_to_a_structured_question_covers_its_dimension_on_the_next_turn(pool: PgPool) {
    let ai = FakeAi::structured(vec![
        Reply(STRUCTURED_ASKING_D1.to_vec()),
        Reply(vec![
            r#"{"reply":"你怎麼看另一個情境？","question_type":"perspective","advance":false,"reason":"r","answered_dimensions":["d1"],"question_dimensions":["d2"],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    say(&app, &actors, &conversation).await;
    say(&app, &actors, &conversation).await;

    let covered: Vec<String> =
        sqlx::query_scalar("SELECT covered_dimensions FROM conversations WHERE id=$1")
            .bind(conversation.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(covered, vec!["d1".to_string()]);
    let requests = ai.requests.lock().unwrap();
    assert!(
        requests[1]
            .messages
            .last()
            .unwrap()
            .content
            .contains(r#""previous_question_dimensions":["d1"]"#),
        "{:?}",
        requests[1].messages.last()
    );
    assert_eq!(
        requests[0].system, requests[1].system,
        "每回合的狀態都在提醒裡，系統提示不變才快取得到"
    );
}

#[sqlx::test]
async fn a_provider_that_rejects_the_schema_falls_back_to_the_delimited_format_without_losing_the_turn(
    pool: PgPool,
) {
    let ai = FakeAi::structured(vec![
        Script::FailStatus(400),
        Reply(vec![
            r#"那只是潤飾呢？<<<META>>>{"question_type":"clarify","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":["d1"],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    let events = say(&app, &actors, &conversation).await;
    assert!(events.iter().any(|(name, _)| name == "done"), "{events:?}");

    let (question_type, dimensions, version): (Option<String>, Vec<String>, String) =
        sqlx::query_as(
            "SELECT question_type, question_dimensions, rules_version FROM messages WHERE conversation_id=$1 AND role='ai'",
        )
        .bind(conversation.parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(question_type.as_deref(), Some("clarify"));
    assert_eq!(dimensions, vec!["d1".to_string()]);
    assert_eq!(version, "dialogue-dimensions-v25");

    assert_eq!(ai.schemas.lock().unwrap().len(), 1, "只有第一次帶 schema");
    let requests = ai.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(!requests[0].system.contains("<<<META>>>"));
    assert!(requests[1].system.contains("<<<META>>>"));
}

/// 供應商收下 schema 卻回純文字（沒有 `reply` 欄位可取）：沒有任何內容送給學生，
/// 與被 400 拒絕同樣退回分隔標記格式，而不是把整則回覆當成沒產出而失敗。
#[sqlx::test]
async fn a_provider_that_ignores_the_schema_falls_back_to_the_delimited_format(pool: PgPool) {
    let ai = FakeAi::structured(vec![
        Reply(vec!["那只是潤飾呢？"]),
        Reply(vec![
            r#"那只是潤飾呢？<<<META>>>{"question_type":"clarify","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":["d1"],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    let events = say(&app, &actors, &conversation).await;
    assert!(events.iter().any(|(name, _)| name == "done"), "{events:?}");
    let shown: String = events
        .iter()
        .filter(|(name, _)| name == "delta")
        .map(|(_, data)| data["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        shown, "那只是潤飾呢？",
        "第一次沒有內容送出，學生只看到一份回覆"
    );

    let (question_type, dimensions, version): (Option<String>, Vec<String>, String) =
        sqlx::query_as(
            "SELECT question_type, question_dimensions, rules_version FROM messages WHERE conversation_id=$1 AND role='ai'",
        )
        .bind(conversation.parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(question_type.as_deref(), Some("clarify"));
    assert_eq!(dimensions, vec!["d1".to_string()]);
    assert_eq!(version, "dialogue-dimensions-v25");

    assert_eq!(ai.schemas.lock().unwrap().len(), 1, "只有第一次帶 schema");
    let requests = ai.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].system.contains("<<<META>>>"));
}

async fn a_retry_after_failure_keeps_the_structured_format(pool: PgPool, failure: Script) {
    let ai = FakeAi::structured(vec![failure, Reply(STRUCTURED_ASKING_D1.to_vec())]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    let events = say(&app, &actors, &conversation).await;
    assert!(events.iter().any(|(name, _)| name == "done"), "{events:?}");
    assert_eq!(ai.schemas.lock().unwrap().len(), 2, "重試仍用結構化輸出");
    assert!(!ai.requests.lock().unwrap()[1].system.contains("<<<META>>>"));
}

/// 只有請求本身被拒絕（400／422）才退回分隔標記格式；連線失敗、限流、伺服器錯誤都不是格式問題。
#[sqlx::test]
async fn a_connection_style_failure_keeps_the_structured_format(pool: PgPool) {
    a_retry_after_failure_keeps_the_structured_format(pool, Script::Fail).await;
}

#[sqlx::test]
async fn a_rate_limit_keeps_the_structured_format(pool: PgPool) {
    a_retry_after_failure_keeps_the_structured_format(pool, Script::FailStatus(429)).await;
}

#[sqlx::test]
async fn a_server_error_keeps_the_structured_format(pool: PgPool) {
    a_retry_after_failure_keeps_the_structured_format(pool, Script::FailStatus(500)).await;
}

#[tokio::test]
async fn forward_migration_retains_existing_results_and_rule_versions() {
    common::with_empty_test_db(|pool| async move {
    use sqlx::migrate::Migrator;
    let all = sqlx::migrate!();
    let old = Migrator {
        migrations: std::borrow::Cow::Owned(
            all.iter()
                .filter(|m| m.version < 20261125000000)
                .cloned()
                .collect(),
        ),
        ..Migrator::DEFAULT
    };
    old.run(&pool).await.unwrap();
    let app = test_app(pool.clone());
    let _actors = seed_actors(&app).await;
    let topic: Uuid =
        sqlx::query_scalar("INSERT INTO topics(title) VALUES('合成舊題目') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
    let conversation: Uuid = sqlx::query_scalar("INSERT INTO conversations(user_id,topic_id,title,status,ended_at) SELECT id,$1,'合成舊對話','ended',now() FROM users WHERE email='student@example.com' RETURNING id")
        .bind(topic).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO summaries(conversation_id,status,stance,reasons,completed_at) VALUES($1,'ready','舊立場','舊理由',now())").bind(conversation).execute(&pool).await.unwrap();
    let scores = json!({"d1":5,"d2":0,"d3":1,"d4":2,"d5":3,"d6":4});
    sqlx::query("INSERT INTO conversation_radar_results(conversation_id,status,scores,rules_version,completed_at) VALUES($1,'ready',$2,'radar-scoring-v1',now())")
        .bind(conversation).bind(&scores).execute(&pool).await.unwrap();
    all.run(&pool).await.unwrap();
    all.run(&pool).await.unwrap();
    let (retained, version, rules, scale): (Value, String, bool, String) = sqlx::query_as("SELECT r.scores,r.rules_version,c.dimension_rules,t.radar_scale FROM conversation_radar_results r JOIN conversations c ON c.id=r.conversation_id JOIN topics t ON t.id=c.topic_id WHERE c.id=$1")
        .bind(conversation).fetch_one(&pool).await.unwrap();
    assert_eq!(retained, scores);
    assert_eq!(version, "radar-scoring-v1");
    assert!(!rules);
    assert_eq!(scale, "legacy");
}).await;
}

const STUDENT_TEXT: &str = "我認為如此，因為這是我的理由。";

async fn last_message_sent(pool: &PgPool, converged: bool, covered: &[&str]) -> (String, String) {
    let wrap = r#"謝謝你的思考。<<<META>>>{"question_type":"wrap_up","advance":true,"reason":"r","answered_dimensions":[],"question_dimensions":[],"response_kind":"answered"}"#;
    let ai = FakeAi::with(vec![Reply(vec![wrap])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(pool, &conversation).await;
    sqlx::query(
        "UPDATE conversations SET stage=3, converge_ready=$2, covered_dimensions=$3 WHERE id=$1",
    )
    .bind(conversation.parse::<Uuid>().unwrap())
    .bind(converged)
    .bind(covered.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    .execute(pool)
    .await
    .unwrap();
    say(&app, &actors, &conversation).await;
    let saved: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id=$1 AND role='student' ORDER BY seq DESC LIMIT 1",
    )
    .bind(conversation.parse::<Uuid>().unwrap())
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(saved, STUDENT_TEXT);
    let requests = ai.requests.lock().unwrap().clone();
    let request = requests.first().expect("the reply request");
    let last = request.messages.last().unwrap();
    assert!(last.content.starts_with(STUDENT_TEXT), "{}", last.content);
    (request.system.clone(), last.content.clone())
}

#[sqlx::test]
async fn converged_but_uncovered_turn_reminds_the_model_which_dimensions_are_missing(pool: PgPool) {
    let (system, last) = last_message_sent(&pool, true, &["d2", "d3", "d4", "d5"]).await;
    assert!(last.contains("不要收尾"), "{last}");
    assert!(
        last.contains("d1「立場1」") && last.contains("d6「立場6」"),
        "{last}"
    );
    assert!(!last.contains("d2「"), "{last}");
    let start = last.find("[system-note-").expect(&last);
    let tag = &last[start + 1..start + 1 + last[start + 1..].find(']').unwrap()];
    assert!(last.trim_end().ends_with(&format!("[/{tag}]")), "{last}");
    assert!(system.contains(&format!("[{tag}]")), "{system}");
}

/// 收斂且六維都覆蓋：請求裡附收尾提醒（staging 2026-12-08 語音實測，原本什麼都不附，AI 多問 21 回合）。
#[sqlx::test]
async fn a_converged_fully_covered_turn_is_told_to_close(pool: PgPool) {
    let (system, last) =
        last_message_sent(&pool, true, &["d1", "d2", "d3", "d4", "d5", "d6"]).await;
    assert!(!last.contains("不要收尾"), "{last}");
    assert!(last.contains("這回合直接收尾"), "{last}");
    let tag = note_tag(&last);
    assert!(last.trim_end().ends_with(&format!("[/{tag}]")), "{last}");
    assert!(system.contains(&format!("[{tag}]")), "{system}");
}

#[sqlx::test]
async fn not_yet_converged_turn_gets_no_coverage_reminder(pool: PgPool) {
    let (system, last) = last_message_sent(&pool, false, &["d2", "d3", "d4", "d5"]).await;
    assert_format_only(&system, &last);
}

fn assert_format_only(system: &str, last: &str) {
    assert!(!last.contains("不要收尾"), "{last}");
    assert!(!last.contains("這回合直接收尾"), "{last}");
    assert!(last.contains("<<<META>>>"), "{last}");
    let tag = note_tag(last);
    assert!(last.trim_end().ends_with(&format!("[/{tag}]")), "{last}");
    assert!(system.contains(&format!("[{tag}]")), "{system}");
}

fn note_tag(last: &str) -> String {
    let start = last.find("[system-note-").expect(last) + 1;
    last[start..start + last[start..].find(']').unwrap()].to_string()
}

/// 回歸（staging 2026-12-08 敷衍 A）：第一則就回「都可以吧」時還沒有上一則 AI 訊息，提醒原本整個不附，
/// 模型就把它改寫成「你是說看情況」。
#[sqlx::test]
async fn a_vague_first_reply_gets_the_note_too(pool: PgPool) {
    let asking = r#"我想先聽你自己的判斷；你會把界線畫在哪裡？<<<META>>>{"question_type":"clarify","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":["d1"],"response_kind":"unclear"}"#;
    let ai = FakeAi::with(vec![Reply(vec![asking])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    let response = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conversation}/messages"),
            Some(&actors.student),
            Some(json!({"content":"都可以吧"})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    text_body(response).await;
    let requests = ai.requests.lock().unwrap();
    let last = &requests[0].messages.last().unwrap().content;
    assert!(last.starts_with("都可以吧"), "{last}");
    assert!(last.contains("不要替學生歸納立場"), "{last}");
    assert!(!last.contains("你上一則問的是"), "{last}");
}

#[sqlx::test]
async fn a_perfunctory_reply_adds_the_note_to_the_request_only(pool: PgPool) {
    let asking = r#"我懂了；那如果只是潤飾呢？<<<META>>>{"question_type":"clarify","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":["d1"],"response_kind":"answered"}"#;
    let ai = FakeAi::with(vec![Reply(vec![asking]), Reply(vec![asking])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    enable(&pool, &conversation).await;
    say(&app, &actors, &conversation).await;
    let response = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conversation}/messages"),
            Some(&actors.student),
            Some(json!({"content":"嗯"})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    text_body(response).await;

    {
        let requests = ai.requests.lock().unwrap();
        let first = &requests[0].messages.last().unwrap().content;
        assert!(!first.contains("只回了幾個字"), "{first}");
        let second = &requests[1].messages.last().unwrap().content;
        assert!(second.starts_with("嗯"), "{second}");
        assert!(second.contains("只回了幾個字"), "{second}");
        assert!(second.contains("「如果只是潤飾呢」"), "{second}");
        assert!(
            requests[1]
                .system
                .contains("Only a note wrapped exactly as")
        );
    }
    let stored: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id=$1 AND role='student' ORDER BY seq DESC LIMIT 1",
    )
    .bind(conversation.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, "嗯");
}
