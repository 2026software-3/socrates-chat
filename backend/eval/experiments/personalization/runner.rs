use socrates_chat_backend::{
    AppState, ai::SystemAiUnavailable, auth::identity::GoogleIdentity,
    books::recommendations::pilot, config::Config,
};
use std::sync::Arc;
#[tokio::main]
async fn main() {
    let mut c = Config::from_env().expect("configuration");
    c.book_verification_cache_ttl = None;
    assert!(c.google_books_api_key.is_some() && c.brave_book_search_key.is_some());
    let pool = sqlx::postgres::PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_read_only=on")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&c.database_url)
        .await
        .unwrap();
    let identity = GoogleIdentity::new(
        &c.google_client_id,
        &c.google_client_secret,
        &c.google_redirect_url,
    )
    .unwrap();
    let state = AppState::new(
        pool,
        c,
        Arc::new(identity),
        Arc::new(SystemAiUnavailable::new("disabled")),
    );
    pilot(&state).await;
}
