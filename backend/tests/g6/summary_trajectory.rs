//! 總結的思考軌跡（起點、關鍵追問）與帶走的問題（#989）。對話都是合成資料。

use crate::common;

use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{Router, http::StatusCode};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::AppState;
use sqlx::{PgPool, migrate::Migrator};
use tracing_subscriber::fmt::MakeWriter;
use uuid::Uuid;

const FIELDS: [&str; 3] = ["starting_point", "key_question", "take_away_question"];
const FIRST_IDEA: &str = "我覺得救五個人比救一個人好，這句是起初的原文。";
const FOLLOW_UP: &str = "你把人數當成標準。\n如果那一個人是你的家人，你還會拉桿嗎？";
const ASKED: &str = "如果那一個人是你的家人，你還會拉桿嗎？";
const FULL: &str = r#"{"stance":"會猶豫","reasons":"關係也重要","starting_point":"人數多的一方應該優先","key_question":"如果那一個人是你的家人,你還會拉桿嗎?","take_away_question":"親近的人和陌生人，該不該用同一把尺衡量？"}"#;

async fn seed_message(pool: &PgPool, conv: &str, role: &str, text: &str) {
    sqlx::query("INSERT INTO messages (conversation_id, role, content) VALUES ($1, $2, $3)")
        .bind(conv.parse::<Uuid>().unwrap())
        .bind(role)
        .bind(text)
        .execute(pool)
        .await
        .unwrap();
}

async fn discussed(app: &Router, pool: &PgPool, a: &Actors) -> String {
    let conv = start_conversation(app, a).await;
    seed_student_message(pool, &conv, FIRST_IDEA).await;
    seed_message(pool, &conv, "ai", FOLLOW_UP).await;
    seed_student_message(pool, &conv, "那我會猶豫，關係也很重要。").await;
    conv
}

async fn end(app: &Router, cookie: &str, conv: &str) {
    let path = format!("/api/conversations/{conv}/end");
    let res = send(app, json_req("POST", &path, Some(cookie), None)).await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
}

async fn set_language(app: &Router, cookie: &str, language: &str) {
    let body = json!({ "language": language });
    let res = send(app, json_req("PATCH", "/api/me", Some(cookie), Some(body))).await;
    assert_eq!(res.status(), StatusCode::OK);
}

async fn completion_awards(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM point_ledger WHERE source_type = 'conversation'")
        .fetch_one(pool)
        .await
        .unwrap()
}

fn state_with(pool: &PgPool, ai: &Arc<FakeAi>) -> AppState {
    register_fixture_pool(pool);
    AppState::new(
        pool.clone(),
        test_config(),
        Arc::new(FakeIdentity),
        ai.clone(),
    )
}

#[sqlx::test]
async fn a_summary_returns_the_starting_point_the_asked_question_and_a_take_away_question(
    pool: PgPool,
) {
    let ai = FakeAi::with(vec![Reply(vec![FULL])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = discussed(&app, &pool, &a).await;
    end(&app, &a.student, &conv).await;

    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(s["status"], "ready");
    assert_eq!(s["stance"], "會猶豫");
    assert_eq!(s["starting_point"], "人數多的一方應該優先");
    assert_eq!(
        s["key_question"], ASKED,
        "回傳保存的原句，不是模型抄寫的版本"
    );
    assert_eq!(
        s["take_away_question"],
        "親近的人和陌生人，該不該用同一把尺衡量？"
    );
    let version: String = sqlx::query_scalar("SELECT rules_version FROM summaries")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(version, "v1.25/zh-TW");
    let requests = ai.requests.lock().unwrap();
    for field in FIELDS {
        assert!(requests[0].system.contains(field), "{field}");
    }
}

#[sqlx::test]
async fn summaries_from_before_the_new_fields_return_null_for_them(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let conv = discussed(&app, &pool, &a).await;
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO summaries (conversation_id, status, stance, reasons, claim, rules_version, completed_at)
         VALUES ($1, 'ready', '舊立場', '舊理由', '舊主張', 'v1.24/zh-TW', now())",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .execute(&pool)
    .await
    .unwrap();

    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(s["stance"], "舊立場");
    assert_eq!(s["claim"], "舊主張");
    for field in FIELDS {
        assert_eq!(s.get(field), Some(&Value::Null), "{field}");
    }
}

/// 每一列：AI 輸出的新欄位、預期的（起點、關鍵追問、帶走的問題）。
#[sqlx::test]
async fn unusable_new_fields_become_null_without_failing_the_summary(pool: PgPool) {
    let long = |s: &str| s.repeat(700);
    let cases = [
        ("缺欄位", json!({}), [None, None, None]),
        (
            "明確的 null",
            json!({"starting_point": null, "key_question": null, "take_away_question": null}),
            [None, None, None],
        ),
        (
            "型別錯誤",
            json!({"starting_point": 3, "key_question": [ASKED], "take_away_question": {"q": "為什麼？"}}),
            [None, None, None],
        ),
        (
            "空白",
            json!({"starting_point": "  ", "key_question": " ", "take_away_question": ""}),
            [None, None, None],
        ),
        (
            "過長時不截斷成半句",
            json!({"starting_point": long("長"), "key_question": ASKED, "take_away_question": long("長") + "？"}),
            [None, Some(ASKED), None],
        ),
        (
            "帶走的問題不是問句",
            json!({"starting_point": "人數優先", "take_away_question": "答案是應該拉桿。"}),
            [Some("人數優先"), None, None],
        ),
        (
            "帶走的問題照抄引導者問過的話",
            json!({"starting_point": "人數優先", "take_away_question": ASKED}),
            [Some("人數優先"), None, None],
        ),
        (
            "起點照抄學生的整句",
            json!({"starting_point": FIRST_IDEA, "take_away_question": "人數重要嗎？"}),
            [None, None, Some("人數重要嗎？")],
        ),
        (
            "起點照抄學生的半句，只差標點與空白",
            json!({"starting_point": "我覺得 救五個人比救一個人好。"}),
            [None, None, None],
        ),
        (
            "起點把學生原句嵌在較長的句子裡",
            json!({"starting_point": "學生表示：我覺得救五個人比救一個人好"}),
            [None, None, None],
        ),
        (
            "帶走的問題引用學生的半句",
            json!({"starting_point": "應該優先救人數較多的一方", "take_away_question": "你說救五個人比救一個人好，那一個人的價值呢？"}),
            [Some("應該優先救人數較多的一方"), None, None],
        ),
        (
            "帶走的問題照抄學生說的話",
            json!({"starting_point": "人數優先", "take_away_question": "那我會猶豫，關係也很重要？"}),
            [Some("人數優先"), None, None],
        ),
        (
            "關鍵追問是模型編的",
            json!({"starting_point": "人數優先", "key_question": "如果是一百個人呢？", "take_away_question": "人數重要嗎？"}),
            [Some("人數優先"), None, Some("人數重要嗎？")],
        ),
        (
            "關鍵追問被改寫",
            json!({"key_question": "如果那一個人是你的媽媽，你還會拉桿嗎？"}),
            [None, None, None],
        ),
        (
            "關鍵追問只截取半句",
            json!({"key_question": "會拉桿嗎？"}),
            [None, None, None],
        ),
        (
            "引用的是學生說的話",
            json!({"key_question": "那我會猶豫，關係也很重要。"}),
            [None, None, None],
        ),
        (
            "引用引導者說的話但不是問句",
            json!({"key_question": "你把人數當成標準。"}),
            [None, None, None],
        ),
    ];
    let scripts = cases
        .iter()
        .map(|(_, fields, _)| {
            let mut output = json!({"stance": "會猶豫", "reasons": "關係也重要"});
            output
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            Reply(vec![Box::leak(output.to_string().into_boxed_str())])
        })
        .collect();
    let ai = FakeAi::with(scripts);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;

    for (i, (case, _, expected)) in cases.iter().enumerate() {
        let conv = discussed(&app, &pool, &a).await;
        end(&app, &a.student, &conv).await;
        let s = settled_summary(&app, &a.student, &conv).await;
        assert_eq!(s["status"], "ready", "{case}");
        assert_eq!(s["reasons"], "關係也重要", "{case}");
        for (field, value) in FIELDS.iter().zip(expected) {
            assert_eq!(s[field].as_str(), *value, "{case}：{field}");
        }
        assert_eq!(ai.request_count(), i + 1, "{case}：不為新欄位重試");
        assert_eq!(completion_awards(&pool).await, i as i64 + 1, "{case}");
    }
}

#[sqlx::test]
async fn only_the_owner_can_read_the_new_fields(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![FULL])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let other = add_student(&app, &a, "sub-other-student", "other-student@example.com").await;
    let conv = discussed(&app, &pool, &a).await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;

    let path = format!("/api/conversations/{conv}/summary");
    for (who, cookie, expected) in [
        ("未登入", None, StatusCode::UNAUTHORIZED),
        ("教師", Some(&a.teacher), StatusCode::FORBIDDEN),
        ("管理者", Some(&a.admin), StatusCode::FORBIDDEN),
        ("名單外帳號", Some(&a.outsider), StatusCode::FORBIDDEN),
        ("其他學生", Some(&other), StatusCode::NOT_FOUND),
    ] {
        let res = send(&app, get(&path, cookie.map(String::as_str))).await;
        assert_eq!(res.status(), expected, "{who}");
        let body = text_body(res).await;
        assert!(
            !body.contains("人數多的一方") && !body.contains(ASKED),
            "{who}"
        );
    }
}

#[sqlx::test]
async fn teacher_and_admin_lists_do_not_carry_the_new_fields(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![FULL])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = discussed(&app, &pool, &a).await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;

    for (cookie, stance) in [(&a.teacher, "會猶豫"), (&a.admin, "message")] {
        let list = all_items(&app, "/api/summaries", cookie).await;
        assert_eq!(list[0]["stance"], stance);
        for field in FIELDS {
            assert!(list[0].get(field).is_none(), "{field}");
        }
        let text = list.to_string();
        for private in ["人數多的一方", ASKED, "同一把尺"] {
            assert!(!text.contains(private), "{private}");
        }
    }
}

#[sqlx::test]
async fn new_fields_are_translated_with_the_summary_but_the_quoted_question_is_not_sent(
    pool: PgPool,
) {
    let missing = r#"{"stance":"Would hesitate","reasons":"Ties matter too","starting_point":"The larger group comes first"}"#;
    let english = r#"{"stance":"Would hesitate","reasons":"Ties matter too","starting_point":"The larger group comes first","take_away_question":"Should one measure fit both?"}"#;
    let spanish = r#"{"stance":"Dudaría","reasons":"Los vínculos importan","starting_point":"Primero el grupo mayor","take_away_question":"¿Sirve la misma medida?"}"#;
    let ai = FakeAi::with(vec![
        Reply(vec![FULL]),
        Reply(vec![missing]),
        Reply(vec![spanish]),
        Reply(vec![english]),
    ]);
    let state = state_with(&pool, &ai);
    let app = socrates_chat_backend::app(state.clone());
    let a = seed_actors(&app).await;
    let conv = discussed(&app, &pool, &a).await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;
    set_language(&app, &a.student, "en").await;

    let pass = || {
        socrates_chat_backend::summary_translation::process_batch(&state, Duration::from_secs(60))
    };
    assert_eq!(pass().await.unwrap(), 2);
    let pending = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(
        pending["translation_pending"], true,
        "漏了欄位的譯文不保存，等下次重試"
    );
    assert!(pending["translation"].is_null());
    assert_eq!(pending["starting_point"], "人數多的一方應該優先");

    sqlx::query("UPDATE summary_translations SET available_at = now() WHERE stance IS NULL")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(pass().await.unwrap(), 1);
    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(
        s["translation"],
        json!({
            "language": "en",
            "stance": "Would hesitate",
            "reasons": "Ties matter too",
            "starting_point": "The larger group comes first",
            "take_away_question": "Should one measure fit both?",
        })
    );
    assert_eq!(s["key_question"], ASKED, "關鍵追問維持對話原句");

    {
        let requests = ai.requests.lock().unwrap();
        assert_eq!(requests.len(), 4);
        for request in &requests[1..] {
            let fields: Value = serde_json::from_str(&request.messages[0].content).unwrap();
            assert_eq!(
                fields,
                json!({
                    "stance": "會猶豫",
                    "reasons": "關係也重要",
                    "starting_point": "人數多的一方應該優先",
                    "take_away_question": "親近的人和陌生人，該不該用同一把尺衡量？",
                }),
                "翻譯請求只帶整理過的欄位，不帶對話原文"
            );
        }
    }

    let path = format!("/api/conversations/{conv}");
    let res = send(&app, json_req("DELETE", &path, Some(&a.student), None)).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM summaries) + (SELECT count(*) FROM summary_translations)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0, "刪除對話時，新欄位與譯文一起刪除");
}

#[sqlx::test]
async fn a_translation_requested_by_a_teacher_is_complete_for_the_student_but_hidden_from_the_teacher(
    pool: PgPool,
) {
    let english = r#"{"stance":"Would hesitate","reasons":"Ties matter too","starting_point":"The larger group comes first","take_away_question":"Should one measure fit both?"}"#;
    let ai = FakeAi::with(vec![Reply(vec![FULL]), Reply(vec![english])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = discussed(&app, &pool, &a).await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;
    set_language(&app, &a.teacher, "en").await;
    set_language(&app, &a.student, "en").await;

    let path = format!("/api/summaries/{conv}/translation");
    let translate = || json_req("POST", &path, Some(&a.teacher), None);
    assert_eq!(send(&app, translate()).await.status(), StatusCode::ACCEPTED);
    wait_until_background_idle().await;
    let res = send(&app, translate()).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        json_body(res).await,
        json!({"language": "en", "stance": "Would hesitate", "reasons": "Ties matter too"})
    );

    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(
        s["translation"]["starting_point"],
        "The larger group comes first"
    );
    assert_eq!(
        s["translation"]["take_away_question"],
        "Should one measure fit both?"
    );
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

struct Sink(Arc<Mutex<Vec<u8>>>);

impl io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Sink;
    fn make_writer(&'a self) -> Sink {
        Sink(self.0.clone())
    }
}

/// tracing 的全域訂閱者整個程序只能設定一次：g6 的其他測試不得再設定。
#[sqlx::test]
async fn logs_never_contain_the_new_fields(pool: PgPool) {
    let logs = Captured::default();
    socrates_chat_backend::logging::json_subscriber()
        .with_writer(logs.clone())
        .with_max_level(tracing::Level::TRACE)
        .init();

    let fabricated = r#"{"stance":"會猶豫","reasons":"關係也重要","starting_point":"MARKER-START","key_question":"MARKER-FAKE？","take_away_question":"MARKER-TAKE？"}"#;
    let ai = FakeAi::with(vec![Reply(vec![fabricated]), Reply(vec!["MARKER-RAW"])]);
    let state = state_with(&pool, &ai);
    let app = socrates_chat_backend::app(state.clone());
    let a = seed_actors(&app).await;
    let conv = discussed(&app, &pool, &a).await;
    end(&app, &a.student, &conv).await;
    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(s["starting_point"], "MARKER-START");
    socrates_chat_backend::summary_translation::process_batch(&state, Duration::from_secs(60))
        .await
        .unwrap();

    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("/api/conversations/"), "沒有收到任何請求日誌");
    for (idx, secret) in ["MARKER-", ASKED, "起初的原文"].iter().enumerate() {
        assert!(!text.contains(secret), "日誌不得含敏感內容（index={idx}）");
    }
}

const TRAJECTORY_VERSION: i64 = 20261218100000;

#[tokio::test]
async fn the_migration_keeps_existing_summaries_and_still_accepts_writes_from_the_old_version() {
    with_empty_test_db(|pool| async move {
        let all = sqlx::migrate!("./migrations");
        Migrator::with_migrations(
            all.iter()
                .filter(|m| m.version < TRAJECTORY_VERSION)
                .cloned()
                .collect(),
        )
        .run(&pool)
        .await
        .unwrap();
        let user = seed_user(&pool, "migration@example.com").await;
        let mut convs = Vec::new();
        for _ in 0..2 {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO conversations (user_id, title, status, ended_at)
                 VALUES ($1, '合成題目', 'ended', now()) RETURNING id",
            )
            .bind(user)
            .fetch_one(&pool)
            .await
            .unwrap();
            convs.push(id);
        }
        // 部署前後都用舊版程式的寫法
        let old_write = |id: Uuid| {
            sqlx::query(
                "INSERT INTO summaries (conversation_id, status, stance, reasons, completed_at)
                 VALUES ($1, 'ready', '立場', '理由', now())",
            )
            .bind(id)
            .execute(&pool)
        };
        let old_translation = |id: Uuid| {
            sqlx::query(
                "INSERT INTO summary_translations (conversation_id, language, stance, reasons)
                 VALUES ($1, 'en', 'Position', 'Reasons')",
            )
            .bind(id)
            .execute(&pool)
        };
        old_write(convs[0]).await.unwrap();
        old_translation(convs[0]).await.unwrap();
        all.run(&pool).await.unwrap();
        old_write(convs[1]).await.unwrap();
        old_translation(convs[1]).await.unwrap();

        let kept: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM summaries s JOIN summary_translations t USING (conversation_id)
             WHERE s.stance = '立場' AND t.stance = 'Position'
               AND s.starting_point IS NULL AND s.key_question IS NULL AND s.take_away_question IS NULL
               AND t.starting_point IS NULL AND t.take_away_question IS NULL",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(kept, 2);
    })
    .await;
}
