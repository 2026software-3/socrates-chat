//! F-18.2-BE（#1000）：學生讀取成就圖鑑與自己的解鎖狀態（S-07.3 第 6 節）。
use crate::common;

use axum::{Router, http::StatusCode};
use chrono::{DateTime, Utc};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    achievements,
    points::{self, Entry, Source},
};
use sqlx::PgPool;
use std::{collections::BTreeSet, num::NonZeroU32};
use uuid::Uuid;

const PATH: &str = "/api/achievements";

async fn user_id(pool: &PgPool, email: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn complete(pool: &PgPool, user: Uuid, at: &str) {
    achievements::record_completed_conversation(
        pool,
        user,
        Uuid::new_v4(),
        at.parse::<DateTime<Utc>>().unwrap(),
    )
    .await
    .unwrap();
}

async fn complete_n(pool: &PgPool, user: Uuid, count: usize) {
    for _ in 0..count {
        complete(pool, user, "2026-10-24T04:00:00Z").await;
    }
}

async fn catalogue(app: &Router, cookie: &str) -> Vec<Value> {
    let res = send(app, get(PATH, Some(cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await.as_array().unwrap().clone()
}

fn find<'a>(list: &'a [Value], id: &str) -> Option<&'a Value> {
    list.iter().find(|item| item["id"] == id)
}

fn unlocked_levels(item: &Value) -> Vec<i64> {
    item["levels"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|level| !level["unlocked_at"].is_null())
        .map(|level| level["level"].as_i64().unwrap())
        .collect()
}

async fn set_enabled(app: &Router, admin: &str, id: &str, enabled: bool) {
    let res = send(
        app,
        json_req(
            "PATCH",
            &format!("/api/admin/achievements/{id}"),
            Some(admin),
            Some(json!({ "enabled": enabled })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// 已結束、有總結與雷達圖結果的對話（只放合成資料）。
async fn scored_conversation(pool: &PgPool, user: Uuid, scores: Value, version: &str) -> Uuid {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO conversations (user_id, title, status, ended_at)
         VALUES ($1, 'synthetic title', 'ended', now()) RETURNING id",
    )
    .bind(user)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO summaries (conversation_id, status, stance, reasons, completed_at)
         VALUES ($1, 'ready', 'synthetic stance', 'synthetic reasons', now())",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO conversation_radar_results
             (conversation_id, status, scores, rules_version, completed_at)
         VALUES ($1, 'ready', $2, $3, now())",
    )
    .bind(id)
    .bind(scores)
    .bind(version)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[sqlx::test]
async fn student_reads_enabled_achievements_with_progress_levels_and_unlock_time(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let me = user_id(&pool, "student@example.com").await;
    complete_n(&pool, me, 6).await;
    let (stored, conversations): (DateTime<Utc>, Vec<Uuid>) = sqlx::query_as(
        "SELECT (SELECT unlocked_at FROM achievement_unlocks
                 WHERE user_id = $1 AND achievement_id = 'dialogue_path' AND level = 1),
                (SELECT array_agg(conversation_id) FROM achievement_completion_events
                 WHERE user_id = $1)",
    )
    .bind(me)
    .fetch_one(&pool)
    .await
    .unwrap();

    let list = catalogue(&app, &a.student).await;

    let ids: Vec<&str> = list.iter().map(|i| i["id"].as_str().unwrap()).collect();
    let expected: Vec<String> =
        sqlx::query_scalar("SELECT id FROM achievements WHERE level = 1 ORDER BY sort_order, id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(ids, expected, "all enabled achievements in display order");

    let path = find(&list, "dialogue_path").unwrap();
    assert_eq!(path["condition_type"], "completed_conversations");
    assert_eq!(path["enabled"], true);
    assert_eq!(
        path["name"],
        json!({"zh_tw": "思辨之路", "en": "Path of Inquiry", "es": "Camino de la indagación"})
    );
    assert_eq!(path["description"]["zh_tw"], "累積完成 {n} 場對話");
    assert_eq!(path["progress"], 6);
    let levels: Vec<(i64, i64, i64, bool)> = path["levels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["level"].as_i64().unwrap(),
                l["threshold"].as_i64().unwrap(),
                l["points"].as_i64().unwrap(),
                l["unlocked_at"].is_null(),
            )
        })
        .collect();
    assert_eq!(
        levels,
        [(1, 5, 10, false), (2, 20, 10, true), (3, 50, 10, true)]
    );
    assert_eq!(
        path["levels"][0]["unlocked_at"]
            .as_str()
            .unwrap()
            .parse::<DateTime<Utc>>()
            .unwrap(),
        stored
    );

    // S-07.3 第 8 節 39：只有這些欄位，不含對話、帳本或管理用欄位。
    for item in &list {
        let keys: BTreeSet<&str> = item
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            BTreeSet::from([
                "id",
                "condition_type",
                "enabled",
                "name",
                "description",
                "progress",
                "levels"
            ])
        );
        for level in item["levels"].as_array().unwrap() {
            let keys: BTreeSet<&str> = level
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(
                keys,
                BTreeSet::from(["level", "threshold", "points", "unlocked_at"])
            );
        }
    }
    let text = Value::from(list).to_string();
    for id in conversations {
        assert!(!text.contains(&id.to_string()));
    }
}

#[sqlx::test]
async fn progress_follows_the_same_rules_as_the_awards(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let me = user_id(&pool, "student@example.com").await;

    let list = catalogue(&app, &a.student).await;
    for item in &list {
        assert_eq!(item["progress"], 0, "{}", item["id"]);
        assert!(unlocked_levels(item).is_empty(), "{}", item["id"]);
    }

    // 連續天數取最長的一段：10/1、10/2、10/3 連續，漏掉 10/4，10/5 重新起算（台北日期）。
    for at in [
        "2026-09-30T16:01:00Z",
        "2026-10-01T16:01:00Z",
        "2026-10-03T15:59:00Z",
        "2026-10-05T04:00:00Z",
    ] {
        complete(&pool, me, at).await;
    }
    let mut tx = pool.begin().await.unwrap();
    let reward = NonZeroU32::new(50).unwrap();
    let entry = Entry::award(me, reward, "task_reward", Source::Task, "synthetic:1");
    assert!(points::record(&mut tx, &entry).await.unwrap());
    achievements::record_task_reward_in_tx(&mut tx, me)
        .await
        .unwrap();
    let entry = Entry::purchase(me, "part_purchase", "synthetic_part", 0);
    assert!(points::record(&mut tx, &entry).await.unwrap());
    achievements::record_part_purchase_in_tx(&mut tx, me)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let list = catalogue(&app, &a.student).await;
    let by_type = |kind: &str| {
        list.iter()
            .filter(|i| i["condition_type"] == kind)
            .map(|i| (i["progress"].as_i64().unwrap(), unlocked_levels(i)))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        by_type("completed_conversations"),
        [(4, vec![1]), (4, vec![]), (4, vec![])]
    );
    assert_eq!(by_type("consecutive_days"), [(3, vec![1]), (3, vec![])]);
    assert_eq!(by_type("first_task_claim"), [(1, vec![1])]);
    assert_eq!(by_type("first_purchase"), [(1, vec![1])]);
    assert_eq!(by_type("dimension_score"), [(0, vec![])]);
    assert_eq!(by_type("distinct_topics"), [(0, vec![])]);
    assert_eq!(by_type("all_dimensions_score"), [(0, vec![])]);
    assert_eq!(by_type("task_claims"), [(1, vec![])]);
    assert_eq!(
        by_type("part_purchases"),
        [(0, vec![])],
        "a free part is not bought with points"
    );
}

#[sqlx::test]
async fn catalogue_has_the_twelve_specified_achievements_and_twenty_levels(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let list = catalogue(&app, &a.student).await;
    let summary: Vec<(&str, &str, Vec<i64>)> = list
        .iter()
        .map(|item| {
            let levels = item["levels"].as_array().unwrap();
            assert!(levels.iter().all(|level| level["points"] == 10));
            (
                item["id"].as_str().unwrap(),
                item["condition_type"].as_str().unwrap(),
                levels
                    .iter()
                    .map(|level| level["threshold"].as_i64().unwrap())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("first_dialogue", "completed_conversations", vec![1]),
            ("dialogue_path", "completed_conversations", vec![5, 20, 50]),
            ("sharp_reasoner", "dimension_score", vec![5]),
            ("three_day_streak", "consecutive_days", vec![3]),
            ("first_task_reward", "first_task_claim", vec![1]),
            ("first_character_part", "first_purchase", vec![1]),
            ("steady_thinker", "consecutive_days", vec![7, 14, 30]),
            ("hundred_dialogues", "completed_conversations", vec![100]),
            ("wide_explorer", "distinct_topics", vec![10]),
            ("all_rounder", "all_dimensions_score", vec![4]),
            ("task_regular", "task_claims", vec![10, 30, 60]),
            ("style_collector", "part_purchases", vec![3, 8, 15]),
        ]
    );
    let explorer = find(&list, "wide_explorer").unwrap();
    assert_eq!(
        explorer["name"],
        json!({"zh_tw": "廣泛涉獵", "en": "Wide Explorer", "es": "Mente curiosa"})
    );
    assert_eq!(explorer["description"]["zh_tw"], "完成 {n} 個不同題目");
}

#[sqlx::test]
async fn dimension_progress_is_the_best_score_that_can_be_awarded(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let me = user_id(&pool, "student@example.com").await;
    let other = seed_user(&pool, "other-student@example.com").await;
    let scores = |best: i64| json!({"d1": 1, "d2": 2, "d3": 0, "d4": best, "d5": 1, "d6": 1});
    let legacy = "radar-scoring-v1";
    scored_conversation(&pool, me, scores(3), legacy).await;
    let best = scored_conversation(&pool, me, scores(4), legacy).await;
    // 不會發成就的分數都不算進度：分數不齊全、立場刻度、他人的對話。
    scored_conversation(&pool, me, json!({"d1": 5}), legacy).await;
    scored_conversation(
        &pool,
        me,
        json!({"d1": 2, "d2": 2, "d3": 2, "d4": 2, "d5": 2, "d6": 2}),
        "radar-stance-v2",
    )
    .await;
    scored_conversation(&pool, other, scores(5), legacy).await;

    let progress = |list: Vec<Value>| {
        list.iter()
            .find(|i| i["condition_type"] == "dimension_score")
            .unwrap()["progress"]
            .clone()
    };
    assert_eq!(progress(catalogue(&app, &a.student).await), 4);
    let list = catalogue(&app, &a.student).await;
    assert_eq!(
        find(&list, "all_rounder").unwrap()["progress"],
        0,
        "the lowest dimension of the best conversation"
    );

    // 分數存在對話上，刪除對話後只剩仍存在的對話（S-07.3 5.4）。
    sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(best)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(progress(catalogue(&app, &a.student).await), 3);

    sqlx::query("DELETE FROM conversation_radar_results r USING conversations c WHERE c.id = r.conversation_id AND c.user_id = $1 AND r.rules_version = $2")
        .bind(me)
        .bind(legacy)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        progress(catalogue(&app, &a.student).await),
        0,
        "stance scores never count toward the score achievement"
    );
}

#[sqlx::test]
async fn another_students_unlocks_and_progress_do_not_leak(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let other_cookie = add_student(&app, &a, "sub-other", "other@example.com").await;
    let other = user_id(&pool, "other@example.com").await;
    complete_n(&pool, other, 5).await;
    // 停用後，只有解鎖過的那位學生看得到。
    set_enabled(&app, &a.admin, "dialogue_path", false).await;

    let mine = catalogue(&app, &a.student).await;
    assert!(find(&mine, "dialogue_path").is_none());
    let first = find(&mine, "first_dialogue").unwrap();
    assert_eq!(first["progress"], 0);
    assert!(unlocked_levels(first).is_empty());
    // 沒有指定他人的方式：帶查詢參數仍只回本人的資料。
    let res = send(
        &app,
        get(&format!("{PATH}?user_id={other}"), Some(&a.student)),
    )
    .await;
    assert_eq!(json_body(res).await, Value::from(mine));

    let theirs = catalogue(&app, &other_cookie).await;
    assert_eq!(find(&theirs, "first_dialogue").unwrap()["progress"], 5);
    assert!(find(&theirs, "dialogue_path").is_some());
}

#[sqlx::test]
async fn disabled_achievements_show_only_what_the_student_unlocked(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let me = user_id(&pool, "student@example.com").await;
    complete_n(&pool, me, 5).await;
    for id in ["first_dialogue", "dialogue_path", "three_day_streak"] {
        set_enabled(&app, &a.admin, id, false).await;
    }

    let list = catalogue(&app, &a.student).await;
    let first = find(&list, "first_dialogue").unwrap();
    assert_eq!(first["enabled"], false);
    assert_eq!(unlocked_levels(first), [1]);
    let path = find(&list, "dialogue_path").unwrap();
    let levels = path["levels"].as_array().unwrap();
    assert_eq!(levels.len(), 1, "levels that can no longer be unlocked");
    assert_eq!(unlocked_levels(path), [1]);
    assert!(
        find(&list, "three_day_streak").is_none(),
        "disabled and never unlocked"
    );

    set_enabled(&app, &a.admin, "dialogue_path", true).await;
    let list = catalogue(&app, &a.student).await;
    let path = find(&list, "dialogue_path").unwrap();
    assert_eq!(path["levels"].as_array().unwrap().len(), 3);
}

#[sqlx::test]
async fn raising_a_threshold_keeps_the_unlocked_level(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let me = user_id(&pool, "student@example.com").await;
    complete_n(&pool, me, 1).await;
    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/achievements/first_dialogue",
            Some(&a.admin),
            Some(json!({"levels": [{"level": 1, "threshold": 3}]})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = catalogue(&app, &a.student).await;
    let first = find(&list, "first_dialogue").unwrap();
    assert_eq!(first["progress"], 1);
    assert_eq!(first["levels"][0]["threshold"], 3);
    assert_eq!(unlocked_levels(first), [1]);
}

#[sqlx::test]
async fn pending_translations_fall_back_to_the_source_text(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    // AI 未設定腳本，翻譯失敗，另外兩種語言維持原文。
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/achievements",
            Some(&a.admin),
            Some(json!({
                "id": "ten_dialogues",
                "condition_type": "completed_conversations",
                "threshold": 10,
                "source_language": "en",
                "name": "Ten Dialogues",
                "description": "Complete ten dialogues",
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    wait_until_background_idle().await;

    let list = catalogue(&app, &a.student).await;
    let item = find(&list, "ten_dialogues").unwrap();
    for language in ["zh_tw", "en", "es"] {
        assert_eq!(item["name"][language], "Ten Dialogues");
        assert_eq!(item["description"][language], "Complete ten dialogues");
    }
}

#[sqlx::test]
async fn empty_catalogue_returns_an_empty_array(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    sqlx::query("DELETE FROM achievements")
        .execute(&pool)
        .await
        .unwrap();
    assert!(catalogue(&app, &a.student).await.is_empty());
}

#[sqlx::test]
async fn only_enrolled_students_can_read_achievements(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    for (cookie, status, code) in [
        (None, StatusCode::UNAUTHORIZED, "unauthorized"),
        (Some(&a.outsider), StatusCode::FORBIDDEN, "not_enrolled"),
        (Some(&a.teacher), StatusCode::FORBIDDEN, "forbidden"),
        (Some(&a.admin), StatusCode::FORBIDDEN, "forbidden"),
    ] {
        let res = send(&app, get(PATH, cookie.map(String::as_str))).await;
        assert_json_error(res, status, code).await;
    }
}

#[sqlx::test]
async fn levels_stay_together_when_another_achievement_sorts_between_them(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    // 種子資料的 dialogue_path 三個等級各有自己的 sort_order（2、3、4），
    // 管理者把別的成就排到中間時，同一個成就仍要合成一筆。
    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/achievements/first_dialogue",
            Some(&a.admin),
            Some(json!({ "sort_order": 3 })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let list = catalogue(&app, &a.student).await;
    let ids: Vec<&str> = list
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    let unique: BTreeSet<&str> = ids.iter().copied().collect();
    assert_eq!(
        ids.len(),
        unique.len(),
        "each achievement appears once: {ids:?}"
    );
    let path = find(&list, "dialogue_path").unwrap();
    assert_eq!(path["levels"].as_array().unwrap().len(), 3);
}
