//! Short-lived Google lookup data, separate from verified works and snapshots.
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, types::Json};

pub(super) struct Lookup {
    pool: PgPool,
    kind: &'static str,
    hash: Vec<u8>,
}

impl Lookup {
    pub(super) fn new(kind: &'static str, key: &str) -> Option<Self> {
        let pool = super::GOOGLE.try_with(|c| c.borrow().pool.clone()).ok()??;
        Some(Self {
            pool,
            kind,
            hash: Sha256::digest(format!("google-v1:{key}")).to_vec(),
        })
    }

    pub(super) async fn read<T: DeserializeOwned + Send + Unpin + 'static>(&self) -> Option<T> {
        let _timer = crate::books::recommendations::trace::stage("google_cache_read");
        let result = sqlx::query_scalar::<_, Json<T>>(
            "SELECT payload FROM google_book_cache WHERE kind=$1 AND lookup_hash=$2
             AND expires_at > clock_timestamp()",
        )
        .bind(self.kind)
        .bind(&self.hash)
        .fetch_optional(&self.pool)
        .await;
        match result {
            Ok(Some(Json(value))) => {
                crate::books::recommendations::trace::record(
                    "google_cache_hit",
                    serde_json::json!({"kind":self.kind}),
                );
                Some(value)
            }
            Ok(None) => None,
            Err(error) => {
                tracing::warn!(class=%crate::error::db_error_class(&error),"Google book cache unavailable");
                None
            }
        }
    }

    pub(super) async fn save<T: Serialize + Sync>(&self, value: &T) {
        if let Err(error)=sqlx::query(
            "INSERT INTO google_book_cache (kind,lookup_hash,payload,expires_at)
             VALUES ($1,$2,$3,clock_timestamp() + CASE WHEN $1='search' THEN interval '1 hour' ELSE interval '24 hours' END)
             ON CONFLICT (kind,lookup_hash) DO UPDATE SET payload=EXCLUDED.payload,expires_at=EXCLUDED.expires_at"
        ).bind(self.kind).bind(&self.hash).bind(Json(value)).execute(&self.pool).await {
            tracing::warn!(class=%crate::error::db_error_class(&error),"Google book cache write failed");
        }
    }
}
