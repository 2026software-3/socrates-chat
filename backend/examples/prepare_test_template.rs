//! 預先將所有 migration 套用到測試 PostgreSQL 的 `template1`，讓之後每個 `#[sqlx::test]`
//! 執行 `CREATE DATABASE` 時直接複製已遷移好的 schema，免去重複執行全部 migration 檔案。
//!
//! 只用於本機／CI／`sbx-test` 的拋棄式測試資料庫；切勿對正式或共用資料庫執行。

use std::str::FromStr;

use sqlx::{Connection, PgConnection, postgres::PgConnectOptions};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("DATABASE_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| dotenvy::var("DATABASE_URL").ok())
        .ok_or("DATABASE_URL must be set")?;

    let opts = PgConnectOptions::from_str(&url)?.database("template1");
    let mut conn = PgConnection::connect_with(&opts).await?;
    sqlx::migrate!("./migrations").run(&mut conn).await?;
    conn.close().await?;
    Ok(())
}
