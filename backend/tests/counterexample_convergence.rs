//! 維度對話第 3 階段的收斂（`converge_ready`）由後端自己數：學生已實質回應、角度不同的反例或對立觀點
//! 達到兩個才算，模型單獨回 `advance=true` 不算。計數每回合從 messages 無狀態推導，回退後重放一致。

mod common;

use axum::http::StatusCode;
use common::{Script, Script::Reply, *};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// 一則分隔標記格式的 AI 回覆。
fn reply(meta: Value) -> Script {
    Reply(vec![leak(format!(
        "我們再想想這個情境，你怎麼看？<<<META>>>{meta}"
    ))])
}

/// 提出一個角度為 `angle` 的反例；`kind` 是模型對學生上一則訊息的回應類型（`response_kind`）。
/// 模型不回報「是否實質回應了上一個反例」：真實模型（2026-12-07 staging）從來不照這個欄位回報，
/// 收斂只能靠後端用 `response_kind` 與上一則回覆是否提出反例自己推導。
fn ask(angle: &str, kind: &str) -> Script {
    reply(json!({
        "question_type": "counterexample",
        "advance": false,
        "reason": "r",
        "answered_dimensions": [],
        "question_dimensions": [],
        "response_kind": kind,
        "counterexample_angle": angle,
    }))
}

/// 一則不是反例的追問（沒有角度標籤），例如釐清或追問理由。
fn ask_plain(question_type: &str, kind: &str) -> Script {
    reply(json!({
        "question_type": question_type,
        "advance": false,
        "reason": "r",
        "answered_dimensions": [],
        "question_dimensions": [],
        "response_kind": kind,
        "counterexample_angle": "",
    }))
}

fn wrap_up() -> Script {
    Reply(vec![leak(format!(
        "謝謝你的思考，今天就到這裡。<<<META>>>{}",
        json!({
            "question_type": "wrap_up",
            "advance": true,
            "reason": "r",
            "answered_dimensions": [],
            "question_dimensions": [],
            "response_kind": "answered",
            "counterexample_angle": "",
        })
    ))])
}

struct Setup {
    app: axum::Router,
    actors: Actors,
    conversation: String,
    id: Uuid,
    pool: PgPool,
}

/// 維度對話、六個維度都已覆蓋（只剩收斂條件決定能不能收尾），從 `stage` 開始。
async fn setup(pool: PgPool, scripts: Vec<Script>, stage: i16) -> Setup {
    setup_with(pool, FakeAi::with(scripts), stage, true).await
}

async fn setup_with(pool: PgPool, ai: std::sync::Arc<FakeAi>, stage: i16, dims: bool) -> Setup {
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    let id: Uuid = conversation.parse().unwrap();
    let dimensions: Vec<_> = (1..=6)
        .map(|n| {
            json!({
                "id": format!("d{n}"),
                "name": {"zh_tw": format!("立場{n}"), "en": format!("Position {n}"), "es": format!("Postura {n}")},
                "description": {"zh_tw":"贊成或反對", "en":"Agree or disagree", "es":"Acuerdo o desacuerdo"},
                "rubric": ["強烈反對", "稍微反對", "無感", "稍微贊成", "強烈贊成"]
            })
        })
        .collect();
    sqlx::query("UPDATE topics SET radar_scale='stance', dimensions=$2, dimensions_prompt_version='topic-stance-dimensions-v1', dimensions_language='zh-TW' WHERE id=(SELECT topic_id FROM conversations WHERE id=$1)")
        .bind(id)
        .bind(sqlx::types::Json(dimensions))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE conversations SET dimension_rules=$3, stage=$2,
             covered_dimensions=ARRAY['d1','d2','d3','d4','d5','d6'] WHERE id=$1",
    )
    .bind(id)
    .bind(stage)
    .bind(dims)
    .execute(&pool)
    .await
    .unwrap();
    Setup {
        app,
        actors,
        conversation,
        id,
        pool,
    }
}

impl Setup {
    /// 學生送出一則訊息，回傳 `done` 事件。
    async fn say(&self, text: &str) -> Value {
        let response = send(
            &self.app,
            json_req(
                "POST",
                &format!("/api/conversations/{}/messages", self.conversation),
                Some(&self.actors.student),
                Some(json!({ "content": text })),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let events = parse_sse(&text_body(response).await);
        events
            .into_iter()
            .find(|(name, _)| name == "done")
            .map(|(_, data)| data)
            .unwrap_or_else(|| panic!("no done event"))
    }

    async fn state(&self) -> (i16, bool, String) {
        sqlx::query_as("SELECT stage, converge_ready, status FROM conversations WHERE id=$1")
            .bind(self.id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

/// 事故重現（staging d05d6e43）：第 3 階段、還沒有任何已回應的反例，模型回 `advance=true` 就讓
/// `converge_ready` 變 true，下一回合模型把仍是問句的訊息標成 `wrap_up`，對話被提前結束。
#[sqlx::test]
async fn advance_alone_in_stage_three_neither_converges_nor_lets_wrap_up_end_the_conversation(
    pool: PgPool,
) {
    let claims_done = reply(json!({
        "question_type": "perspective",
        "advance": true,
        "reason": "兩個反例都已回應",
        "answered_dimensions": [],
        "question_dimensions": [],
        "response_kind": "answered",
    }));
    let s = setup(pool, vec![claims_done, wrap_up()], 3).await;

    let done = s.say("我覺得還是應該拉桿。").await;
    assert_eq!(done["suggest_end"], false, "{done}");
    assert_eq!(s.state().await, (3, false, "active".into()));

    let done = s.say("嗯，可能吧。").await;
    assert_eq!(done["ended"], false, "{done}");
    assert_eq!(s.state().await, (3, false, "active".into()));
}

/// 兩個角度不同的反例、各自被學生實質回應才收斂；`advance` 一直是 false 也一樣，模型不必宣稱。
#[sqlx::test]
async fn two_substantively_answered_counterexamples_from_different_angles_converge(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            ask("對旁觀者的代價", "answered"),
            ask("規則被濫用的風險", "answered"),
            ask("", "answered"),
            wrap_up(),
        ],
        3,
    )
    .await;

    for (n, expected) in [(0, false), (1, false), (2, true)] {
        let done = s.say(&format!("合成回答 {n}，因為這樣比較公平。")).await;
        assert_eq!(done["suggest_end"], expected, "turn {n}: {done}");
        assert_eq!(done["ended"], false, "turn {n}: {done}");
    }
    let done = s.say("我想我的立場更清楚了。").await;
    assert_eq!(done["ended"], true, "{done}");
    assert_eq!(s.state().await, (3, true, "ended".into()));
}

/// 同一個情境換個說法重問（同一個角度標籤，大小寫與空白不同）只算一個。
#[sqlx::test]
async fn the_same_angle_asked_again_counts_once(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            ask("Cost to bystanders", "answered"),
            ask("  cost   TO bystanders ", "answered"),
            ask("", "answered"),
        ],
        3,
    )
    .await;
    for n in 0..3 {
        let done = s.say(&format!("合成回答 {n}，因為代價太大。")).await;
        assert_eq!(done["suggest_end"], false, "turn {n}: {done}");
    }
    assert_eq!(s.state().await, (3, false, "active".into()));
}

/// 冒犯、不在乎、離題、不清楚都不算實質回應。
#[sqlx::test]
async fn refusal_indifference_and_off_topic_answers_do_not_count(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            ask("角度一", "answered"),
            ask("角度二", "offended"),
            ask("角度三", "indifferent"),
            ask("角度四", "off_topic"),
            ask("角度五", "unclear"),
            ask("", "answered"),
        ],
        3,
    )
    .await;
    for n in 0..5 {
        let done = s.say(&format!("合成回答 {n}")).await;
        assert_eq!(done["suggest_end"], false, "turn {n}: {done}");
    }
    // 只有最後一個（角度五）被實質回應：一個不夠
    let done = s.say("因為這樣比較公平。").await;
    assert_eq!(done["suggest_end"], false, "{done}");
}

/// 第 3 階段以前提出的反例不算；晉級到第 3 階段那一則回覆裡提出的反例算。
#[sqlx::test]
async fn only_counterexamples_asked_in_stage_three_count(pool: PgPool) {
    let advance_and_ask = reply(json!({
        "question_type": "counterexample",
        "advance": true,
        "reason": "r",
        "answered_dimensions": [],
        "question_dimensions": [],
        "response_kind": "answered",
        "counterexample_angle": "角度乙",
    }));
    let s = setup(
        pool,
        vec![
            ask("角度甲", "answered"),
            advance_and_ask,
            ask("角度丙", "answered"),
            ask("", "answered"),
        ],
        2,
    )
    .await;
    let done = s.say("合成回答一").await;
    assert_eq!(
        (done["stage"].clone(), done["suggest_end"].clone()),
        (json!(2), json!(false))
    );
    let done = s.say("合成回答二").await;
    assert_eq!(
        (done["stage"].clone(), done["suggest_end"].clone()),
        (json!(3), json!(false))
    );
    let done = s.say("合成回答三").await;
    assert_eq!(done["suggest_end"], false, "只有角度乙算：{done}");
    let done = s.say("合成回答四").await;
    assert_eq!(done["suggest_end"], true, "角度乙、丙：{done}");

    let angles: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT counterexample_angle FROM messages WHERE conversation_id=$1 AND role='ai' ORDER BY seq",
    )
    .bind(s.id)
    .fetch_all(&s.pool)
    .await
    .unwrap();
    assert_eq!(
        angles,
        [None, Some("角度乙".into()), Some("角度丙".into()), None]
    );
}

/// 回退到某則學生訊息（刪掉它與之後的訊息、恢復它存的狀態）後重放同樣的對話，收斂狀態與第一次相同；
/// 計數沒有存在對話列上，不會因回退而漂移。
#[sqlx::test]
async fn rewinding_and_replaying_reaches_the_same_convergence(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            ask("角度一", "answered"),
            ask("角度二", "answered"),
            ask("", "answered"),
            // 重放回退掉的那一輪
            ask("", "answered"),
        ],
        3,
    )
    .await;
    for n in 0..3 {
        s.say(&format!("合成回答 {n}，理由是公平。")).await;
    }
    assert_eq!(s.state().await, (3, true, "active".into()));

    // 回退到第三則學生訊息（它回應了角度二）
    let (seq, stage, ready, covered, turn): (i64, i16, bool, Vec<String>, i32) = sqlx::query_as(
        "SELECT seq, rewind_stage, rewind_converge_ready, rewind_covered_dimensions, rewind_turn_count
         FROM messages WHERE conversation_id=$1 AND role='student' ORDER BY seq OFFSET 2 LIMIT 1",
    )
    .bind(s.id)
    .fetch_one(&s.pool)
    .await
    .unwrap();
    assert!(!ready, "送出這則時還只回應了一個反例");
    sqlx::query("DELETE FROM messages WHERE conversation_id=$1 AND seq >= $2")
        .bind(s.id)
        .bind(seq)
        .execute(&s.pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE conversations SET stage=$2, converge_ready=$3, covered_dimensions=$4, turn_count=$5
         WHERE id=$1",
    )
    .bind(s.id)
    .bind(stage)
    .bind(ready)
    .bind(covered)
    .bind(turn - 1)
    .execute(&s.pool)
    .await
    .unwrap();

    let done = s.say("合成回答 2，理由是公平。").await;
    assert_eq!(done["suggest_end"], true, "{done}");
    assert_eq!(s.state().await, (3, true, "active".into()));
}

/// 結構化輸出（JSON schema）走同一套計數。
#[sqlx::test]
async fn structured_replies_are_counted_the_same_way(pool: PgPool) {
    fn object(angle: &str) -> Script {
        Reply(vec![leak(
            json!({
                "reply": "我們再想想這個情境，你怎麼看？",
                "question_type": "counterexample",
                "advance": true,
                "reason": "r",
                "answered_dimensions": [],
                "question_dimensions": [],
                "response_kind": "answered",
                "counterexample_angle": angle,
            })
            .to_string(),
        )])
    }
    let ai = FakeAi::structured(vec![object("角度一"), object("角度二"), object("")]);
    let s = setup_with(pool, ai.clone(), 3, true).await;
    let mut seen = Vec::new();
    for n in 0..3 {
        seen.push(s.say(&format!("合成回答 {n}，理由是公平。")).await["suggest_end"].clone());
    }
    assert_eq!(seen, [json!(false), json!(false), json!(true)]);
    let schema = &ai.schemas.lock().unwrap()[0].schema;
    assert!(schema["properties"].get("counterexample_angle").is_some());
    assert!(
        schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("counterexample_angle"))
    );
    // 「學生是否實質回應了反例」不再讓模型自報：真實模型一直回 false，收斂因此永遠達不到
    assert!(
        schema["properties"]
            .get("counterexample_answered")
            .is_none(),
        "schema 不該再要求 counterexample_answered"
    );
    let requests = ai.requests.lock().unwrap();
    for request in requests.iter() {
        assert!(
            !request.system.contains("counterexample_answered"),
            "提示不該再提 counterexample_answered：{}",
            request.system
        );
    }
}

/// 模型看得到已提出過的反例角度與是否已回應，追問同一情境時才能沿用同一個標籤。
#[sqlx::test]
async fn the_prompt_lists_the_angles_already_asked(pool: PgPool) {
    let ai = FakeAi::with(vec![
        ask("角度一", "answered"),
        ask("角度二", "answered"),
        ask("", "answered"),
    ]);
    let s = setup_with(pool, ai.clone(), 3, true).await;
    for n in 0..3 {
        s.say(&format!("合成回答 {n}")).await;
    }
    let requests = ai.requests.lock().unwrap();
    assert!(
        requests[2]
            .system
            .contains(r#""counterexample_angles":[{"angle":"角度一","answered":true},{"angle":"角度二","answered":false}]"#),
        "{}",
        requests[2].system
    );
}

/// 舊規則（非維度）對話不受影響：仍由第 3 階段的 `advance` 設定收斂，也不存反例欄位。
#[sqlx::test]
async fn conversations_without_dimension_rules_keep_the_advance_rule(pool: PgPool) {
    let ai = FakeAi::with(vec![ask("角度一", "answered"), wrap_up()]);
    let s = setup_with(pool, ai, 3, false).await;
    let advance = s.say("合成回答").await;
    assert_eq!(
        advance["suggest_end"], false,
        "ask() 的 advance 是 false：{advance}"
    );
    let (angle, answered): (Option<String>, Option<bool>) = sqlx::query_as(
        "SELECT counterexample_angle, counterexample_answered FROM messages
         WHERE conversation_id=$1 AND role='ai'",
    )
    .bind(s.id)
    .fetch_one(&s.pool)
    .await
    .unwrap();
    assert_eq!((angle, answered), (None, None));
    let done = s.say("合成回答二").await;
    assert_eq!(done["suggest_end"], true, "{done}");
}

/// 反例欄位只放在 AI 訊息上，角度標籤不得是空字串。
#[sqlx::test]
async fn counterexample_columns_are_only_on_ai_messages(pool: PgPool) {
    let s = setup(pool, vec![], 3).await;
    let insert = |role: &'static str, angle: Option<&'static str>, answered: Option<bool>| {
        let pool = s.pool.clone();
        let id = s.id;
        async move {
            sqlx::query(
                "INSERT INTO messages (conversation_id, role, content, counterexample_angle, counterexample_answered)
                 VALUES ($1, $2, '合成內容', $3, $4)",
            )
            .bind(id)
            .bind(role)
            .bind(angle)
            .bind(answered)
            .execute(&pool)
            .await
        }
    };
    assert!(insert("ai", Some("角度"), Some(false)).await.is_ok());
    assert!(insert("ai", None, Some(true)).await.is_ok());
    assert!(insert("ai", None, None).await.is_ok());
    assert!(insert("student", None, None).await.is_ok());
    assert!(insert("student", Some("角度"), None).await.is_err());
    assert!(insert("student", None, Some(false)).await.is_err());
    assert!(insert("ai", Some(""), Some(false)).await.is_err());
}

/// 已經 `converge_ready=true` 的維度對話（包含規則改版前就收斂的進行中對話）不會因為舊訊息沒有角度標籤而
/// 倒退回 false；回退時 `converge_ready` 由學生訊息上的 `rewind_converge_ready` 還原。
#[sqlx::test]
async fn an_already_converged_conversation_does_not_fall_back_to_unconverged(pool: PgPool) {
    let s = setup(pool, vec![ask("", "answered")], 3).await;
    sqlx::query("UPDATE conversations SET converge_ready = true WHERE id = $1")
        .bind(s.id)
        .execute(&s.pool)
        .await
        .unwrap();

    let done = s.say("合成回答，因為這樣比較公平。").await;
    assert_eq!(done["suggest_end"], true, "{done}");
    assert_eq!(s.state().await, (3, true, "active".into()));
}

/// 語音沒聽到的 AI 回覆（`heard_chars = 0`）一樣算問過：前端文字完整顯示、學生看得到問題
/// （同維度覆蓋，07261d70）。把它從序列抽掉會讓角度少算一個而收斂不了。
#[sqlx::test]
async fn an_unheard_ai_reply_still_counts_for_convergence(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            ask("對旁觀者的代價", "answered"),
            ask("規則被濫用的風險", "answered"),
            ask("", "answered"),
        ],
        3,
    )
    .await;
    s.say("合成回答 0，因為代價太大。").await;
    s.say("合成回答 1，因為規則會被濫用。").await;
    sqlx::query(
        "UPDATE messages SET heard_chars = 0
         WHERE id = (SELECT id FROM messages WHERE conversation_id = $1 AND role = 'ai'
                     ORDER BY seq LIMIT 1)",
    )
    .bind(s.id)
    .execute(&s.pool)
    .await
    .unwrap();

    let done = s.say("合成回答 2，因為我想清楚了。").await;
    assert_eq!(done["suggest_end"], true, "{done}");
    assert_eq!(s.state().await, (3, true, "active".into()));
}

/// 回歸（2026-12-07 staging 真實對話）：模型從不回報「學生是否實質回應了反例」，收斂卻必須達得到。
/// 學生每次都有針對性地回答（`response_kind=answered`），上一則回覆提出了反例，後端自己判定已回應。
#[sqlx::test]
async fn convergence_is_reached_without_the_model_reporting_that_the_counterexample_was_answered(
    pool: PgPool,
) {
    let s = setup(
        pool,
        vec![
            ask_plain("reason", "answered"),
            ask("角度一", "answered"),
            ask("角度二", "answered"),
            ask("", "answered"),
        ],
        3,
    )
    .await;
    let mut seen = Vec::new();
    for n in 0..4 {
        seen.push(s.say(&format!("合成回答 {n}，因為這樣比較公平。")).await["suggest_end"].clone());
    }
    // 第 1 則是追問理由、沒有反例；角度一被第 3 則回應、角度二被第 4 則回應
    assert_eq!(
        seen,
        [json!(false), json!(false), json!(false), json!(true)]
    );
}

/// 模型殘留的舊欄位 `counterexample_answered` 不再有任何作用：它宣稱「已回應」，但學生離題，
/// 後端以 `response_kind` 為準，不算。
#[sqlx::test]
async fn a_legacy_answered_claim_from_the_model_is_ignored(pool: PgPool) {
    let off_topic_but_claims_answered = reply(json!({
        "question_type": "counterexample",
        "advance": false,
        "reason": "r",
        "answered_dimensions": [],
        "question_dimensions": [],
        "response_kind": "off_topic",
        "counterexample_angle": "角度二",
        "counterexample_answered": true,
    }));
    let s = setup(
        pool,
        vec![
            ask("角度一", "answered"),
            off_topic_but_claims_answered,
            ask("", "answered"),
        ],
        3,
    )
    .await;
    for n in 0..3 {
        let done = s.say(&format!("合成回答 {n}，因為這樣比較公平。")).await;
        assert_eq!(done["suggest_end"], false, "turn {n}: {done}");
    }
    assert_eq!(s.state().await, (3, false, "active".into()));
}
