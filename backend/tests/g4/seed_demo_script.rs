use socrates_chat_backend::demo;
use sqlx::PgPool;

fn classroom_block() -> String {
    let script = include_str!("../../../scripts/seed-demo.sh").replace("\r\n", "\n");
    let start = script.find("<<'SQL'\n").expect("first SQL block") + "<<'SQL'\n".len();
    let end = start + script[start..].find("\nSQL\n").expect("end of SQL block");
    script[start..end].to_owned()
}

#[sqlx::test]
async fn demo_classrooms_keep_using_the_system_key(pool: PgPool) {
    demo::seed_accounts(&pool).await.unwrap();
    // 內容是版本控制中的腳本本身，不含任何外部輸入
    sqlx::raw_sql(sqlx::AssertSqlSafe(classroom_block()))
        .execute(&pool)
        .await
        .unwrap();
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
