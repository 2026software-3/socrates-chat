//! Index public catalog data without reading conversations or starting the server.
use socrates_chat_backend::{
    ai::embeddings::Embeddings,
    books::recommendations::{BookDigests, index_catalog},
};
#[expect(
    clippy::disallowed_methods,
    reason = "獨立執行檔安裝自己的全域 subscriber"
)]
#[tokio::main]
async fn main() -> Result<(), &'static str> {
    tracing_subscriber::fmt()
        .with_env_filter("book_digest=info")
        .json()
        .init();
    let cipher = socrates_chat_backend::config::teacher_key_cipher_from_env()
        .map_err(|_| "invalid TEACHER_KEY_ENCRYPTION_KEYS")?;
    let client = Embeddings::from_env(cipher.clone())
        .ok_or("configure BOOK_EMBEDDING_MODEL and TEACHER_KEY_ENCRYPTION_KEYS")?;
    let db = std::env::var("DATABASE_URL").map_err(|_| "missing database URL")?;
    let pool = sqlx::PgPool::connect(&db)
        .await
        .map_err(|_| "database unavailable")?;
    let stats = index_catalog(&pool, &client).await?;
    for (i, n) in stats.request_tokens.iter().enumerate() {
        println!("request={} tokens={}", i + 1, n);
    }
    println!(
        "indexed={} requests={} tokens={}",
        stats.indexed, stats.calls, stats.tokens
    );
    if let Some(digests) = BookDigests::from_env(cipher) {
        println!("digests_updated={}", digests.index(&pool, None).await?);
    }
    Ok(())
}
