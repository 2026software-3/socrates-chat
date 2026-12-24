//! Shared public-book identities. No conversation, student, or personalized recommendation fields.
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, types::Json};
use std::time::Duration;

use crate::books::sources::{RecommendationEdition, isbn13};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VerifiedName {
    pub title: String,
    pub author: String,
    pub isbn: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Clone, Copy)]
pub enum Status {
    Unconfirmed,
    NameConfirmed,
    Confirmed,
    Conflict,
    SourceFailed,
}
impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Unconfirmed => "unconfirmed",
            Self::NameConfirmed => "name_confirmed",
            Self::Confirmed => "confirmed",
            Self::Conflict => "conflict",
            Self::SourceFailed => "source_failed",
        }
    }
}

pub struct Key<'a> {
    pub title: &'a str,
    pub author: &'a str,
    pub language: &'a str,
    pub rules_version: &'a str,
    pub web_verified: bool,
}

#[derive(sqlx::FromRow)]
pub struct Identity {
    #[sqlx(json)]
    pub name: VerifiedName,
    #[sqlx(json)]
    pub editions: Vec<RecommendationEdition>,
}

fn normalized(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub async fn find(pool: &PgPool, key: &Key<'_>) -> Result<Option<Identity>, sqlx::Error> {
    sqlx::query_as(
        "SELECT name, editions FROM book_verifications
         WHERE title_key=$1 AND author_key=$2 AND language=$3 AND rules_version=$4
           AND web_verified=$5 AND status='confirmed' AND expires_at > clock_timestamp()",
    )
    .bind(normalized(key.title))
    .bind(normalized(key.author))
    .bind(key.language)
    .bind(key.rules_version)
    .bind(key.web_verified)
    .fetch_optional(pool)
    .await
}

pub async fn purge_expired(pool: &PgPool) -> Result<u64, sqlx::Error> {
    Ok(
        sqlx::query("DELETE FROM book_verifications WHERE expires_at <= clock_timestamp()")
            .execute(pool)
            .await?
            .rows_affected(),
    )
}

pub(crate) fn spawn_cleanup(pool: PgPool) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if let Err(error) =
                sqlx::query("DELETE FROM google_book_cache WHERE expires_at <= clock_timestamp()")
                    .execute(&pool)
                    .await
            {
                tracing::warn!(class=%crate::error::db_error_class(&error),"Google book cache cleanup failed");
            }
            if let Err(error) = purge_expired(&pool).await {
                tracing::warn!(class = %crate::error::db_error_class(&error), "shared book verification cleanup failed");
            }
        }
    });
}

pub(crate) fn edition_keys(editions: &[RecommendationEdition]) -> Vec<String> {
    let mut identities = std::collections::BTreeSet::new();
    for edition in editions {
        if let Some(isbn) = edition.book.isbn.as_deref().and_then(isbn13) {
            identities.insert(format!("isbn:{isbn}"));
        } else {
            identities.insert(format!(
                "{}:{}",
                edition.book.source, edition.book.source_id
            ));
        }
    }
    identities.into_iter().collect()
}

pub async fn record(
    pool: &PgPool,
    key: &Key<'_>,
    status: Status,
    name: Option<&VerifiedName>,
    editions: &[RecommendationEdition],
    ttl: Duration,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO book_verifications
           (proposal_title,proposal_author,title_key,author_key,language,rules_version,web_verified,status,name,editions,expires_at,identities)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,clock_timestamp()+make_interval(secs=>$11),$12)
         ON CONFLICT (title_key,author_key,language,rules_version,web_verified) DO UPDATE
         SET name=EXCLUDED.name,
             editions=CASE WHEN book_verifications.status='confirmed' AND EXCLUDED.status='confirmed'
                 AND NOT (book_verifications.identities && EXCLUDED.identities)
                 THEN book_verifications.editions || EXCLUDED.editions ELSE EXCLUDED.editions END,
             status=CASE WHEN book_verifications.status='conflict' AND EXCLUDED.status='confirmed' THEN 'conflict'
                 WHEN book_verifications.status='confirmed' AND EXCLUDED.status='confirmed'
                 AND NOT (book_verifications.identities && EXCLUDED.identities)
                 THEN 'conflict' ELSE EXCLUDED.status END,
             identities=EXCLUDED.identities,
             checked_at=EXCLUDED.checked_at, expires_at=EXCLUDED.expires_at
         WHERE book_verifications.status <> 'confirmed' OR book_verifications.expires_at <= clock_timestamp()
            OR EXCLUDED.status='confirmed'",
    )
    .bind(key.title)
    .bind(key.author)
    .bind(normalized(key.title))
    .bind(normalized(key.author))
    .bind(key.language)
    .bind(key.rules_version)
    .bind(key.web_verified)
    .bind(status.as_str())
    .bind(name.map(Json))
    .bind(Json(editions))
    .bind(ttl.as_secs_f64())
    .bind(edition_keys(editions))
    .execute(pool)
    .await?;
    Ok(())
}
