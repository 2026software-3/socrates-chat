use socrates_chat_backend::{catalog, demo};
use sqlx::PgPool;

/// 腳本裡依序執行的 SQL 區塊。
fn sql_blocks() -> Vec<String> {
    let script = include_str!("../../../scripts/seed-demo.sh").replace("\r\n", "\n");
    script
        .split("<<'SQL'\n")
        .skip(1)
        .map(|rest| {
            let end = rest.find("\nSQL\n").expect("end of SQL block");
            rest[..end].to_owned()
        })
        .collect()
}

async fn seed(pool: &PgPool) {
    // 與 main.rs 啟動時相同：先有內建題目，才有示範帳號
    catalog::seed_builtin_topics(pool).await.unwrap();
    demo::seed_accounts(pool).await.unwrap();
    for block in sql_blocks() {
        // 內容是版本控制中的腳本本身，不含任何外部輸入
        sqlx::raw_sql(sqlx::AssertSqlSafe(block))
            .execute(pool)
            .await
            .unwrap();
    }
}

#[sqlx::test]
async fn demo_classrooms_keep_using_the_system_key(pool: PgPool) {
    seed(&pool).await;
    let rows: Vec<(String, bool)> = sqlx::query_as(
        "SELECT name, ai_transitional FROM classrooms WHERE description LIKE '[demo]%' ORDER BY name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 3);
    for (name, transitional) in rows {
        assert!(transitional, "{name} 應為過渡中");
    }
}

#[sqlx::test]
async fn the_whole_script_can_be_run_repeatedly(pool: PgPool) {
    seed(&pool).await;
    seed(&pool).await;
    let (activities, with_topic, conversations, ungrouped): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM activities WHERE description LIKE '[demo]%'),
                (SELECT count(*) FROM activity_topics),
                (SELECT count(*) FROM conversations WHERE topic_id IS NOT NULL),
                (SELECT count(*) FROM summaries WHERE status = 'ready' AND claim_group_id IS NULL)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (activities, with_topic, conversations, ungrouped),
        (9, 9, 26, 0)
    );
}
