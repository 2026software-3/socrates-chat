use crate::common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;

async fn outfits(app: &Router, cookie: &str) -> Value {
    let res = send(app, get("/api/outfits", Some(cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await
}

async fn save(
    app: &Router,
    cookie: Option<&str>,
    number: &str,
    body: Value,
) -> axum::response::Response {
    let path = format!("/api/outfits/{number}");
    send(app, json_req("PUT", &path, cookie, Some(body))).await
}

/// 直接寫入兌換紀錄，讓學生擁有部件。
async fn own(pool: &PgPool, part: &str) {
    sqlx::query("INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, unit_price) SELECT id, -30, 'part_purchase', 'purchase', $1, 30 FROM users WHERE email='student@example.com'")
        .bind(part).execute(pool).await.unwrap();
}

async fn activate(app: &Router, cookie: Option<&str>, number: &str) -> axum::response::Response {
    let path = format!("/api/outfits/{number}/active");
    send(app, json_req("PUT", &path, cookie, None)).await
}

/// 三套造型各自是不是使用中。
async fn active(app: &Router, cookie: &str) -> Vec<bool> {
    let outfits = outfits(app, cookie).await;
    outfits
        .as_array()
        .unwrap()
        .iter()
        .map(|outfit| outfit["active"].as_bool().unwrap())
        .collect()
}

/// 從沒選過的學生，使用中的是造型 1。
fn default_outfit(number: i32) -> Value {
    json!({"number": number, "active": number == 1, "clothes": "robe_classic", "shoes": "sandals", "accessory": null, "hat": null})
}

fn all_defaults() -> Value {
    json!([default_outfit(1), default_outfit(2), default_outfit(3)])
}

#[sqlx::test]
async fn new_student_gets_three_default_outfits_without_points_or_achievements(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;

    assert_eq!(outfits(&app, &a.student).await, all_defaults());

    let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM point_ledger")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(entries, 0);
}

#[sqlx::test]
async fn saved_outfit_is_kept_and_the_others_do_not_change(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    own(&pool, "straw_hat").await;

    let body =
        json!({"clothes": "robe_classic", "shoes": null, "accessory": "round", "hat": "straw_hat"});
    let saved = json!({"number": 2, "active": true, "clothes": "robe_classic", "shoes": null, "accessory": "round", "hat": "straw_hat"});
    let res = save(&app, Some(&a.student), "2", body).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await, saved);
    // 儲存的那套成為使用中，其他兩套的穿戴不變
    let mut first = default_outfit(1);
    first["active"] = json!(false);
    assert_eq!(
        outfits(&app, &a.student).await,
        json!([first, saved, default_outfit(3)])
    );

    // 再存一次就取代；四類都可以空著
    let body = json!({"clothes": null, "shoes": null, "accessory": null, "hat": null});
    let empty = json!({"number": 2, "active": true, "clothes": null, "shoes": null, "accessory": null, "hat": null});
    let res = save(&app, Some(&a.student), "2", body).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(outfits(&app, &a.student).await[1], empty);
}

#[sqlx::test]
async fn unowned_unknown_or_misplaced_parts_are_refused_and_keep_the_saved_outfit(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let body = json!({"clothes": null, "shoes": "sandals", "accessory": "round", "hat": null});
    let res = save(&app, Some(&a.student), "1", body).await;
    assert_eq!(res.status(), StatusCode::OK);
    let before = outfits(&app, &a.student).await;

    for (slot, part, status, code) in [
        ("hat", "straw_hat", StatusCode::CONFLICT, "part_not_owned"),
        ("hat", "missing", StatusCode::BAD_REQUEST, "invalid_part"),
        ("hat", "", StatusCode::BAD_REQUEST, "invalid_part"),
        (
            "hat",
            "合成\u{0}部件",
            StatusCode::BAD_REQUEST,
            "invalid_part",
        ),
        // 已擁有，但不是帽子
        ("hat", "sandals", StatusCode::BAD_REQUEST, "invalid_part"),
    ] {
        let mut body =
            json!({"clothes": "robe_classic", "shoes": "sandals", "accessory": null, "hat": null});
        body[slot] = json!(part);
        let res = save(&app, Some(&a.student), "1", body).await;
        assert_json_error(res, status, code).await;
    }
    assert_eq!(outfits(&app, &a.student).await, before);
}

#[sqlx::test]
async fn malformed_requests_are_refused(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    // 少一類不能當成卸下，否則會不小心清掉學生的穿戴
    for body in [
        json!({"clothes": "robe_classic", "shoes": "sandals", "accessory": null}),
        json!({"clothes": 1, "shoes": null, "accessory": null, "hat": null}),
        json!({"clothes": null, "shoes": null, "accessory": null, "hat": null, "hair": null}),
        json!({}),
    ] {
        let res = save(&app, Some(&a.student), "1", body).await;
        assert_json_error(res, StatusCode::UNPROCESSABLE_ENTITY, "invalid_body").await;
    }
    for number in ["0", "4", "-1"] {
        let body = json!({"clothes": null, "shoes": null, "accessory": null, "hat": null});
        let res = save(&app, Some(&a.student), number, body).await;
        assert_json_error(res, StatusCode::NOT_FOUND, "not_found").await;
    }
    assert_eq!(outfits(&app, &a.student).await, all_defaults());
}

#[sqlx::test]
async fn owned_parts_stay_wearable_after_they_are_retired(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    own(&pool, "straw_hat").await;
    let body = json!({"clothes": "robe_classic", "shoes": "sandals", "accessory": null, "hat": "straw_hat"});
    let res = save(&app, Some(&a.student), "1", body.clone()).await;
    assert_eq!(res.status(), StatusCode::OK);

    sqlx::query("UPDATE store_parts SET enabled=false")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(outfits(&app, &a.student).await[0]["hat"], "straw_hat");
    let res = save(&app, Some(&a.student), "3", body).await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// 已儲存的部件後來不能用時，只有那一類變成空的，學生仍能讀取並重新儲存。
#[sqlx::test]
async fn saved_parts_that_became_unusable_are_left_empty(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    own(&pool, "straw_hat").await;
    own(&pool, "hoop").await;
    own(&pool, "sneakers").await;
    let body = json!({"clothes": "robe_classic", "shoes": "sneakers", "accessory": "hoop", "hat": "straw_hat"});
    let res = save(&app, Some(&a.student), "1", body).await;
    assert_eq!(res.status(), StatusCode::OK);

    // 部件被移除、改了類別、不再擁有
    sqlx::query("DELETE FROM store_parts WHERE id='straw_hat'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE store_parts SET category='hat', sort_order=50 WHERE id='hoop'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM point_ledger WHERE source_id='sneakers'")
        .execute(&pool)
        .await
        .unwrap();

    let mut outfit = outfits(&app, &a.student).await[0].clone();
    assert_eq!(
        outfit,
        json!({"number": 1, "active": true, "clothes": "robe_classic", "shoes": null, "accessory": null, "hat": null})
    );
    let fields = outfit.as_object_mut().unwrap();
    fields.remove("number");
    fields.remove("active");
    let res = save(&app, Some(&a.student), "1", outfit).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test]
async fn only_enrolled_students_reach_their_own_outfits(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let body = json!({"clothes": null, "shoes": null, "accessory": "round", "hat": null});
    for (cookie, status, code) in [
        (None, StatusCode::UNAUTHORIZED, "unauthorized"),
        (Some(&a.outsider), StatusCode::FORBIDDEN, "not_enrolled"),
        (Some(&a.teacher), StatusCode::FORBIDDEN, "forbidden"),
        (Some(&a.admin), StatusCode::FORBIDDEN, "forbidden"),
    ] {
        let cookie = cookie.map(String::as_str);
        let res = send(&app, get("/api/outfits", cookie)).await;
        assert_json_error(res, status, code).await;
        let res = save(&app, cookie, "1", body.clone()).await;
        assert_json_error(res, status, code).await;
        let res = activate(&app, cookie, "2").await;
        assert_json_error(res, status, code).await;
    }

    let other = add_student(&app, &a, "other-student", "other@example.com").await;
    let res = save(&app, Some(&other), "1", body).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(outfits(&app, &other).await[0]["accessory"], "round");
    let res = activate(&app, Some(&other), "3").await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(active(&app, &other).await, [false, false, true]);
    assert_eq!(outfits(&app, &a.student).await, all_defaults());
}

#[sqlx::test]
async fn chosen_outfit_replaces_the_active_one_and_stays_after_signing_in_again(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    assert_eq!(active(&app, &a.student).await, [true, false, false]);

    // 還沒儲存過的造型也可以選；重複選同一套結果不變
    for _ in 0..2 {
        let res = activate(&app, Some(&a.student), "2").await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        assert_eq!(active(&app, &a.student).await, [false, true, false]);
    }

    let again = login_as(&app, "sub-student", "student@example.com").await;
    assert_eq!(active(&app, &again).await, [false, true, false]);
}

#[sqlx::test]
async fn saving_an_outfit_puts_it_on_and_a_refused_one_does_not(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;

    let body = json!({"clothes": null, "shoes": "sandals", "accessory": "round", "hat": null});
    let saved = json!({"number": 2, "active": true, "clothes": null, "shoes": "sandals", "accessory": "round", "hat": null});
    let res = save(&app, Some(&a.student), "2", body).await;
    assert_eq!(json_body(res).await, saved);
    assert_eq!(outfits(&app, &a.student).await[1], saved);
    assert_eq!(active(&app, &a.student).await, [false, true, false]);

    // 尚未擁有的部件不能儲存，也不會換上那一套
    let refused = json!({"clothes": null, "shoes": null, "accessory": null, "hat": "straw_hat"});
    let res = save(&app, Some(&a.student), "3", refused).await;
    assert_json_error(res, StatusCode::CONFLICT, "part_not_owned").await;
    assert_eq!(active(&app, &a.student).await, [false, true, false]);
}

#[sqlx::test]
async fn unknown_outfit_numbers_cannot_be_active(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    for number in ["0", "4", "-1"] {
        let res = activate(&app, Some(&a.student), number).await;
        assert_json_error(res, StatusCode::NOT_FOUND, "not_found").await;
    }
    assert_eq!(active(&app, &a.student).await, [true, false, false]);
}
