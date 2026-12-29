use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn seed(pool: &PgPool, price: i32, enabled: bool) {
    sqlx::query("INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price, enabled) VALUES ('synthetic_part', 'hat', 101, '測試部件', 'Test part', 'Pieza de prueba', $1, $2)")
        .bind(price).bind(enabled).execute(pool).await.unwrap();
}

/// 模擬舊客戶端的空請求：沒有本文，也沒有 Content-Type。
fn buy(part: &str, cookie: Option<&str>, body: Option<Value>) -> Request<Body> {
    let bare = body.is_none();
    let path = format!("/api/parts/{part}/purchase");
    let mut req = json_req("POST", &path, cookie, body);
    if bare {
        req.headers_mut().remove(header::CONTENT_TYPE);
    }
    req
}

fn buy_at(part: &str, student: &str, price: i32) -> Request<Body> {
    buy(part, Some(student), Some(json!({"expected_price": price})))
}

async fn catalog(app: &axum::Router, student: &str) -> Vec<Value> {
    let res = send(app, get("/api/parts", Some(student))).await;
    assert_eq!(res.status(), StatusCode::OK);
    serde_json::from_value(json_body(res).await).unwrap()
}

async fn listed(app: &axum::Router, student: &str, id: &str) -> Value {
    let parts = catalog(app, student).await;
    parts.into_iter().find(|part| part["id"] == id).unwrap()
}

async fn student_with_points(pool: &PgPool, points: i32) -> Uuid {
    let id = sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id) VALUES ($1, $2, 'test', 'admin_adjustment', 'synthetic')")
        .bind(id).bind(points).execute(pool).await.unwrap();
    id
}

/// 帳本除了 `student_with_points` 給的點數以外沒有其他紀錄：沒扣點、沒擁有、也沒解鎖成就。
async fn assert_nothing_bought(pool: &PgPool, user_id: Uuid) {
    let sources: Vec<String> =
        sqlx::query_scalar("SELECT source_type FROM point_ledger WHERE user_id=$1")
            .bind(user_id)
            .fetch_all(pool)
            .await
            .unwrap();
    assert_eq!(sources, ["admin_adjustment"]);
}

#[sqlx::test]
async fn purchase_with_the_confirmed_price_charges_that_price(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_with_points(&pool, 50).await;
    seed(&pool, 30, true).await;

    let body = json!({"expected_price": 30});
    let res = send(&app, buy("synthetic_part", Some(&a.student), Some(body))).await;

    assert_eq!(res.status(), StatusCode::OK);
    let part = json_body(res).await;
    assert_eq!(part["owned"], true);
    assert_eq!(part["price"], 30);
    let charged: i32 = sqlx::query_scalar(
        "SELECT delta FROM point_ledger WHERE user_id=$1 AND source_type='purchase'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(charged, -30);
}

#[sqlx::test]
async fn purchase_is_refused_when_the_price_differs_from_the_confirmed_one(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_with_points(&pool, 40).await;
    // 漲到買不起、漲價但買得起、降價：都要讓學生先看到新價格
    seed(&pool, 45, true).await;
    for current in [45, 35, 10] {
        sqlx::query("UPDATE store_parts SET price=$1")
            .bind(current)
            .execute(&pool)
            .await
            .unwrap();
        let body = json!({"expected_price": 30});
        let res = send(&app, buy("synthetic_part", Some(&a.student), Some(body))).await;
        assert_json_error(res, StatusCode::CONFLICT, "price_changed").await;
    }
    assert_nothing_bought(&pool, user_id).await;
    let part = listed(&app, &a.student, "synthetic_part").await;
    assert_eq!(part["owned"], false);
}

/// 管理者的改價還沒提交時送出兌換：兌換等改價完成，再用新價格比對。
#[sqlx::test]
async fn purchase_waits_for_a_concurrent_price_change(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_with_points(&pool, 50).await;
    seed(&pool, 30, true).await;

    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE store_parts SET price=45 WHERE id='synthetic_part'")
        .execute(&mut *tx)
        .await
        .unwrap();
    let commit = async {
        wait_until_blocked_on_lock(&pool).await;
        tx.commit().await.unwrap();
    };
    let body = json!({"expected_price": 30});
    let purchase = send(&app, buy("synthetic_part", Some(&a.student), Some(body)));
    let (res, ()) = tokio::join!(purchase, commit);

    assert_json_error(res, StatusCode::CONFLICT, "price_changed").await;
    assert_nothing_bought(&pool, user_id).await;
}

#[sqlx::test]
async fn purchase_rejects_an_invalid_confirmed_price(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_with_points(&pool, 50).await;
    seed(&pool, 30, true).await;

    let body = json!({"expected_price": -1});
    let res = send(&app, buy("synthetic_part", Some(&a.student), Some(body))).await;
    assert_json_error(res, StatusCode::BAD_REQUEST, "invalid_request").await;
    // 有本文就必須帶價格，打錯欄位名稱不能被當成「沒有確認價格」而照扣
    for body in [
        json!([30]),
        json!({"expected_price": 1.5}),
        json!({"expected_price": "30"}),
        json!({"expected_price": null}),
        json!({"expected_price": 2_147_483_648_i64}),
        json!({"expectedPrice": 30}),
        json!({"expected_price": 30, "price": 30}),
        json!({}),
    ] {
        let res = send(&app, buy("synthetic_part", Some(&a.student), Some(body))).await;
        assert_json_error(res, StatusCode::UNPROCESSABLE_ENTITY, "invalid_body").await;
    }
    assert_nothing_bought(&pool, user_id).await;
}

/// 沒有 Content-Type 仍須驗證本文，空本文不得扣點。
#[sqlx::test]
async fn purchase_requires_a_body_even_without_content_type(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_with_points(&pool, 50).await;
    seed(&pool, 45, true).await;
    let raw = |cookie: Option<&str>, body: &'static str| {
        let mut req = buy("synthetic_part", cookie, None);
        *req.body_mut() = Body::from(body);
        send(&app, req)
    };
    let student = Some(a.student.as_str());

    let res = raw(student, "").await;
    assert_json_error(res, StatusCode::BAD_REQUEST, "bad_request").await;
    // 沒有 Content-Type
    let res = raw(student, r#"{"expected_price": 30}"#).await;
    assert_json_error(res, StatusCode::CONFLICT, "price_changed").await;
    let res = raw(student, "null").await;
    assert_json_error(res, StatusCode::UNPROCESSABLE_ENTITY, "invalid_body").await;
    let res = raw(student, "{").await;
    assert_json_error(res, StatusCode::BAD_REQUEST, "bad_request").await;
    // 先驗證身分，再看本文
    let res = raw(None, "{").await;
    assert_json_error(res, StatusCode::UNAUTHORIZED, "unauthorized").await;
    let res = raw(Some(&a.teacher), "{").await;
    assert_json_error(res, StatusCode::FORBIDDEN, "forbidden").await;
    assert_nothing_bought(&pool, user_id).await;
}

#[sqlx::test]
async fn confirmed_price_does_not_change_authorization_or_existing_errors(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_with_points(&pool, 20).await;
    seed(&pool, 30, true).await;
    let try_buy = |part: &'static str, cookie: Option<&str>, price: i32| {
        let body = json!({"expected_price": price});
        send(&app, buy(part, cookie, Some(body)))
    };

    for (cookie, status, code) in [
        (None, StatusCode::UNAUTHORIZED, "unauthorized"),
        (Some(&a.outsider), StatusCode::FORBIDDEN, "not_enrolled"),
        (Some(&a.teacher), StatusCode::FORBIDDEN, "forbidden"),
        (Some(&a.admin), StatusCode::FORBIDDEN, "forbidden"),
    ] {
        let res = try_buy("synthetic_part", cookie.map(String::as_str), 30).await;
        assert_json_error(res, status, code).await;
    }
    let student = Some(a.student.as_str());
    let res = try_buy("missing", student, 30).await;
    assert_json_error(res, StatusCode::NOT_FOUND, "not_found").await;
    let res = try_buy("synthetic_part", student, 30).await;
    assert_json_error(res, StatusCode::CONFLICT, "insufficient_points").await;
    assert_nothing_bought(&pool, user_id).await;

    // 已擁有、已停用時，即使價格也變了，仍回原本的錯誤
    sqlx::query("UPDATE store_parts SET price=20")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        try_buy("synthetic_part", student, 20).await.status(),
        StatusCode::OK
    );
    let res = try_buy("synthetic_part", student, 30).await;
    assert_json_error(res, StatusCode::CONFLICT, "part_owned").await;
    sqlx::query("UPDATE store_parts SET enabled=false")
        .execute(&pool)
        .await
        .unwrap();
    let res = try_buy("synthetic_part", student, 30).await;
    assert_json_error(res, StatusCode::NOT_FOUND, "not_found").await;
}

#[sqlx::test]
async fn purchasing_with_sufficient_balance_unlocks_part_and_achievement_once(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    seed(&pool, 30, true).await;
    sqlx::query("INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id) VALUES ($1, 50, 'test', 'admin_adjustment', 'synthetic')").bind(user_id).execute(&pool).await.unwrap();
    let part = listed(&app, &a.student, "synthetic_part").await;
    assert_eq!(part["owned"], false);
    let first = send(&app, buy_at("synthetic_part", &a.student, 30)).await;
    assert_eq!(first.status(), StatusCode::OK);
    let again = send(&app, buy_at("synthetic_part", &a.student, 30)).await;
    assert_eq!(again.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(again).await["error"]["code"], "part_owned");
    let entries: Vec<(String, i32)> = sqlx::query_as(
        "SELECT source_type, delta FROM point_ledger WHERE user_id=$1 ORDER BY source_type",
    )
    .bind(user_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        entries,
        vec![
            ("achievement".into(), 10),
            ("admin_adjustment".into(), 50),
            ("purchase".into(), -30)
        ]
    );
    let part = listed(&app, &a.student, "synthetic_part").await;
    assert_eq!(part["owned"], true);
}

#[sqlx::test]
async fn insufficient_disabled_and_other_user_requests_do_not_purchase(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    seed(&pool, 30, true).await;
    let attempt = send(&app, buy_at("synthetic_part", &a.student, 30)).await;
    assert_eq!(attempt.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(attempt).await["error"]["code"],
        "insufficient_points"
    );
    sqlx::query("UPDATE store_parts SET enabled=false WHERE id='synthetic_part'")
        .execute(&pool)
        .await
        .unwrap();
    let attempt = send(&app, buy_at("synthetic_part", &a.student, 30)).await;
    assert_eq!(attempt.status(), StatusCode::NOT_FOUND);
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(a.teacher.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            send(&app, buy("synthetic_part", cookie, None))
                .await
                .status(),
            status
        );
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM point_ledger WHERE user_id=$1 AND source_type IN ('purchase', 'achievement')").bind(user_id).fetch_one(&pool).await.unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test]
async fn simultaneous_purchases_cannot_spend_the_same_balance_twice(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    seed(&pool, 30, true).await;
    sqlx::query("INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price, enabled) VALUES ('second', 'hat', 102, '二號', 'Second', 'Segunda', 30, true)").execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id) VALUES ($1, 30, 'test', 'admin_adjustment', 'synthetic')").bind(user_id).execute(&pool).await.unwrap();
    let left = send(&app, buy_at("synthetic_part", &a.student, 30));
    let right = send(&app, buy_at("second", &a.student, 30));
    let (left, right) = tokio::join!(left, right);
    let mut statuses = [left.status(), right.status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM point_ledger WHERE user_id=$1 AND source_type='purchase'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
}

#[sqlx::test]
async fn only_admin_can_change_price_and_status_and_changes_are_audited(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    seed(&pool, 30, true).await;
    let negative = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/parts/synthetic_part",
            Some(&a.admin),
            Some(json!({"price": -1, "enabled": true})),
        ),
    )
    .await;
    assert_eq!(negative.status(), StatusCode::BAD_REQUEST);
    let fractional = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/parts/synthetic_part",
            Some(&a.admin),
            Some(json!({"price": 1.5, "enabled": true})),
        ),
    )
    .await;
    assert_json_error(fractional, StatusCode::UNPROCESSABLE_ENTITY, "invalid_body").await;
    let non_boolean = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/parts/synthetic_part",
            Some(&a.admin),
            Some(json!({"price": 30, "enabled": "yes"})),
        ),
    )
    .await;
    assert_json_error(
        non_boolean,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_body",
    )
    .await;
    let audits_before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_logs WHERE action='part_updated'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(audits_before, 0);
    let body = json!({"price": 12, "enabled": false});
    for cookie in [&a.student, &a.teacher, &a.outsider] {
        assert_eq!(
            send(
                &app,
                json_req(
                    "PATCH",
                    "/api/admin/parts/synthetic_part",
                    Some(cookie),
                    Some(body.clone())
                )
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        send(
            &app,
            json_req(
                "PATCH",
                "/api/admin/parts/synthetic_part",
                None,
                Some(body.clone())
            )
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let result = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/parts/synthetic_part",
            Some(&a.admin),
            Some(body),
        ),
    )
    .await;
    assert_eq!(result.status(), StatusCode::OK);
    let audit: (serde_json::Value, serde_json::Value) = sqlx::query_as("SELECT old_value, new_value FROM audit_logs WHERE action='part_updated' AND target_email='synthetic_part'").fetch_one(&pool).await.unwrap();
    assert_eq!(audit.0["price"], 30);
    assert_eq!(audit.1["price"], 12);
}

#[sqlx::test]
async fn free_purchase_is_recorded_and_owned_part_remains_visible_after_disable(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    seed(&pool, 0, true).await;
    assert_eq!(
        send(&app, buy_at("synthetic_part", &a.student, 0))
            .await
            .status(),
        StatusCode::OK
    );
    let price: (i32, Option<i32>) = sqlx::query_as(
        "SELECT delta, unit_price FROM point_ledger WHERE user_id=$1 AND source_type='purchase'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(price, (0, Some(0)));
    sqlx::query("UPDATE store_parts SET enabled=false, price=99 WHERE id='synthetic_part'")
        .execute(&pool)
        .await
        .unwrap();
    let part = listed(&app, &a.student, "synthetic_part").await;
    assert_eq!(part["owned"], true);
    assert_eq!(part["enabled"], false);
}

#[sqlx::test]
async fn failed_achievement_unlock_rolls_back_purchase(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    seed(&pool, 0, true).await;
    sqlx::raw_sql("CREATE FUNCTION reject_part_achievement() RETURNS trigger AS $$ BEGIN IF NEW.achievement_id = 'first_character_part' THEN RAISE EXCEPTION 'synthetic error'; END IF; RETURN NEW; END $$ LANGUAGE plpgsql; CREATE TRIGGER reject_part_achievement BEFORE INSERT ON achievement_unlocks FOR EACH ROW EXECUTE FUNCTION reject_part_achievement();").execute(&pool).await.unwrap();
    let response = send(&app, buy_at("synthetic_part", &a.student, 0)).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let request_id = response.headers()["x-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        json_body(response).await,
        json!({"error": {"code": "internal", "request_id": request_id}})
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM point_ledger WHERE user_id=$1 AND source_type='purchase'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn migration_preserves_existing_audit_actions_and_records() {
    common::with_empty_test_db(|pool| async move {
    let migrator = sqlx::migrate!();
    migrator.run_to(20261107000300, &pool).await.unwrap();
    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (email) VALUES ('purchase-upgrade@example.com') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO audit_logs (actor_id, action, target_email) VALUES ($1, 'achievement_created', 'synthetic')").bind(user_id).execute(&pool).await.unwrap();
    sqlx::raw_sql("DO $$ DECLARE old_rule text; BEGIN SELECT pg_get_expr(conbin, conrelid) INTO STRICT old_rule FROM pg_constraint WHERE conrelid='audit_logs'::regclass AND conname='audit_logs_action_check'; ALTER TABLE audit_logs DROP CONSTRAINT audit_logs_action_check; EXECUTE format('ALTER TABLE audit_logs ADD CONSTRAINT audit_logs_action_check CHECK ((%s) OR action = %L)', old_rule, 'task_updated'); END $$;").execute(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_logs WHERE action='achievement_created'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1);
    sqlx::query("INSERT INTO audit_logs (actor_id, action, target_email) VALUES ($1, 'achievement_updated', 'synthetic'), ($1, 'part_updated', 'synthetic'), ($1, 'task_updated', 'synthetic')").bind(user_id).execute(&pool).await.unwrap();
}).await;
}

/// 上架的全部部件（S-07.1 第 3 節）：類別、同類排序、識別碼、價格。
const CATALOG: [(&str, i64, &str, i64); 24] = [
    ("clothes", 1, "robe_classic", 0),
    ("clothes", 2, "robe_trim", 30),
    ("clothes", 3, "top_06", 30),
    ("clothes", 11, "lunar_gown", 30),
    ("clothes", 12, "painter_smock", 30),
    ("clothes", 21, "doctor_coat", 30),
    ("clothes", 22, "santa_suit", 30),
    ("shoes", 1, "sandals", 0),
    ("shoes", 2, "sneakers", 30),
    ("shoes", 3, "boots", 30),
    ("shoes", 11, "embroidered_shoes", 30),
    ("shoes", 21, "doctor_shoes", 30),
    ("shoes", 22, "santa_boots", 30),
    ("accessory", 1, "round", 0),
    ("accessory", 2, "sunglasses", 30),
    ("accessory", 3, "hoop", 30),
    ("accessory", 11, "ear_brush", 30),
    ("accessory", 21, "face_mask", 30),
    ("hat", 1, "olive_wreath", 0),
    ("hat", 2, "mortarboard", 30),
    ("hat", 3, "straw_hat", 30),
    ("hat", 11, "fortune_hat", 30),
    ("hat", 12, "beret", 30),
    ("hat", 21, "santa_hat", 30),
];
const FREE_PARTS: [&str; 4] = ["robe_classic", "sandals", "round", "olive_wreath"];

fn owned_ids(parts: &[Value]) -> Vec<&str> {
    let owned = parts.iter().filter(|part| part["owned"] == true);
    owned.map(|part| part["id"].as_str().unwrap()).collect()
}

#[sqlx::test]
async fn students_browse_the_parts_by_category_and_own_the_free_ones(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let parts = catalog(&app, &a.student).await;

    let shown: Vec<_> = parts
        .iter()
        .map(|part| {
            (
                part["category"].as_str().unwrap(),
                part["sort_order"].as_i64().unwrap(),
                part["id"].as_str().unwrap(),
                part["price"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(shown, CATALOG);
    for part in &parts {
        assert_eq!(part["enabled"], true);
        for name in ["name_zh_tw", "name_en", "name_es"] {
            assert_ne!(part[name], "", "{} has no {name}", part["id"]);
        }
    }
    assert_eq!(owned_ids(&parts), FREE_PARTS);

    // 預設擁有不算解鎖：沒有帳本紀錄，也不解鎖「時尚入門」
    let entries: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM point_ledger) + (SELECT count(*) FROM achievement_unlocks)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(entries, 0);
}

#[sqlx::test]
async fn only_enrolled_students_can_browse_parts(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    for (cookie, status, code) in [
        (None, StatusCode::UNAUTHORIZED, "unauthorized"),
        (Some(&a.outsider), StatusCode::FORBIDDEN, "not_enrolled"),
        (Some(&a.teacher), StatusCode::FORBIDDEN, "forbidden"),
    ] {
        let res = send(&app, get("/api/parts", cookie.map(String::as_str))).await;
        assert_json_error(res, status, code).await;
    }
}

/// 調價或停用後仍擁有，也不能再花點數買一次。
#[sqlx::test]
async fn free_parts_stay_owned_and_cannot_be_purchased(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_with_points(&pool, 50).await;
    let set = |enabled: bool| {
        let body = json!({"price": 20, "enabled": enabled});
        let path = "/api/admin/parts/sandals";
        send(&app, json_req("PATCH", path, Some(&a.admin), Some(body)))
    };

    let updated = json_body(set(true).await).await;
    assert_eq!(updated["category"], "shoes");
    assert_eq!(updated["sort_order"], 1);
    let body = json!({"expected_price": 20});
    let res = send(&app, buy("sandals", Some(&a.student), Some(body))).await;
    assert_json_error(res, StatusCode::CONFLICT, "part_owned").await;
    assert_nothing_bought(&pool, user_id).await;

    assert_eq!(set(false).await.status(), StatusCode::OK);
    let part = listed(&app, &a.student, "sandals").await;
    assert_eq!(part["owned"], true);
    assert_eq!(part["enabled"], false);
}

#[sqlx::test]
async fn administrators_see_parts_in_the_same_order(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let parts = json_body(send(&app, get("/api/admin/parts", Some(&a.admin))).await).await;
    let ids: Vec<_> = parts
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, CATALOG.map(|(_, _, id, _)| id));
}

#[sqlx::test]
async fn the_database_rejects_unknown_categories_and_shared_positions(pool: PgPool) {
    for (category, position, code) in [
        ("hair", 9, "23514"),
        ("hat", 0, "23514"),
        ("hat", 1, "23505"),
    ] {
        let result = sqlx::query("INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price) VALUES ('synthetic', $1, $2, '測試', 'Test', 'Prueba', 30)")
            .bind(category)
            .bind(position)
            .execute(&pool)
            .await;
        let error = result.unwrap_err().into_database_error().unwrap();
        assert_eq!(error.code().as_deref(), Some(code), "{category} {position}");
    }
}

/// 升級前就有的部件與購買紀錄要保留；升級前就註冊的學生也擁有免費部件。
#[tokio::test]
async fn migration_keeps_existing_parts_and_gives_existing_students_the_free_ones() {
    common::with_empty_test_db(|pool| async move {
        let migrator = sqlx::migrate!();
        migrator.run_to(20261224000100, &pool).await.unwrap();
        sqlx::query("INSERT INTO store_parts (id, name_zh_tw, name_en, name_es, price, enabled) VALUES ('sneakers', '球鞋', 'Trainers', 'Deportivas', 45, false), ('old_part', '舊部件', 'Old part', 'Pieza antigua', 20, true)")
            .execute(&pool).await.unwrap();
        let app = test_app(pool.clone());
        let a = seed_actors(&app).await;
        let user_id: Uuid =
            sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query("INSERT INTO point_ledger (user_id, delta, unit_price, reason, source_type, source_id) VALUES ($1, -20, 20, 'part_purchase', 'purchase', 'old_part')")
            .bind(user_id).execute(&pool).await.unwrap();

        migrator.run(&pool).await.unwrap();
        migrator.run(&pool).await.unwrap();

        // 管理者改過的名稱、價格與狀態不被首批資料蓋掉
        let kept: (String, i32, bool, String, i32) = sqlx::query_as("SELECT name_zh_tw, price, enabled, category, sort_order FROM store_parts WHERE id='sneakers'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(kept, ("球鞋".into(), 45, false, "shoes".into(), 2));
        // 不在清單內的舊部件沒有 3D 與縮圖，停止兌換，但買過的學生仍擁有
        let parts = catalog(&app, &a.student).await;
        assert_eq!(owned_ids(&parts), ["robe_classic", "sandals", "round", "old_part", "olive_wreath"]);
        assert_eq!(listed(&app, &a.student, "old_part").await["enabled"], false);
    })
    .await;
}
