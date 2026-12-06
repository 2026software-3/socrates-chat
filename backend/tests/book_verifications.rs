//! Public bibliographic identity persistence, using synthetic books and isolated databases.
use socrates_chat_backend::{
    book_sources::{BookCandidate, RecommendationEdition},
    book_verifications::{self, Key, Status, VerifiedName},
};
use sqlx::PgPool;
use std::time::Duration;

fn key() -> Key<'static> {
    Key {
        title: "合成書",
        author: "Synthetic Author",
        language: "zh-TW",
        rules_version: "test-v1",
        web_verified: true,
    }
}
fn name() -> VerifiedName {
    VerifiedName {
        title: "合成書的正式名稱".into(),
        author: "Synthetic Author".into(),
        isbn: Some("9780306406157".into()),
        source_url: Some("https://example.test/book".into()),
        quote: Some("合成書的正式名稱 Synthetic Author 9780306406157".into()),
    }
}
fn edition(id: &str, isbn: &str) -> RecommendationEdition {
    RecommendationEdition {
        work_id: None,
        book: BookCandidate {
            source: "Google Books".into(),
            source_id: id.into(),
            title: "合成書的正式名稱".into(),
            authors: Some("Synthetic Author".into()),
            language: Some("zh".into()),
            publication_year: None,
            isbn: Some(isbn.into()),
            source_url: Some(format!("https://books.google.com/books?id={id}")),
            description: None,
        },
    }
}

#[sqlx::test]
async fn concurrent_conflicting_identities_are_not_silently_reused(pool: PgPool) {
    let key = key();
    let name = name();
    let first = [edition("synthetic-first", "9780306406157")];
    let second = [edition("synthetic-second", "9783161484100")];
    let ttl = Duration::from_secs(86400);
    let (first, second) = tokio::join!(
        book_verifications::record(&pool, &key, Status::Confirmed, Some(&name), &first, ttl),
        book_verifications::record(&pool, &key, Status::Confirmed, Some(&name), &second, ttl),
    );
    first.unwrap();
    second.unwrap();
    assert!(
        book_verifications::find(&pool, &key)
            .await
            .unwrap()
            .is_none(),
        "contradictory confirmed versions must require a new verification"
    );
    let (count, status): (i64, String) =
        sqlx::query_as("SELECT count(*) OVER (),status FROM book_verifications")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1);
    assert_eq!(status, "conflict");
    let refreshed = [edition("synthetic-first", "9780306406157")];
    book_verifications::record(&pool, &key, Status::Confirmed, Some(&name), &refreshed, ttl)
        .await
        .unwrap();
    assert!(
        book_verifications::find(&pool, &key)
            .await
            .unwrap()
            .is_none(),
        "a late confirmation must not erase an already detected conflict"
    );
    book_verifications::record(&pool, &key, Status::NameConfirmed, Some(&name), &[], ttl)
        .await
        .unwrap();
    book_verifications::record(&pool, &key, Status::Confirmed, Some(&name), &refreshed, ttl)
        .await
        .unwrap();
    assert!(
        book_verifications::find(&pool, &key)
            .await
            .unwrap()
            .is_some(),
        "a new complete check can resolve an earlier conflict"
    );
}

#[sqlx::test]
async fn the_same_provider_id_cannot_override_conflicting_verified_isbns(pool: PgPool) {
    let key = key();
    let first_name = name();
    let mut second_name = name();
    second_name.isbn = Some("9783161484100".into());
    second_name.quote = Some("合成書的正式名稱 Synthetic Author 9783161484100".into());
    let first = [edition("synthetic-same-id", "9780306406157")];
    let second = [edition("synthetic-same-id", "9783161484100")];
    let ttl = Duration::from_secs(86400);
    book_verifications::record(
        &pool,
        &key,
        Status::Confirmed,
        Some(&first_name),
        &first,
        ttl,
    )
    .await
    .unwrap();
    book_verifications::record(
        &pool,
        &key,
        Status::Confirmed,
        Some(&second_name),
        &second,
        ttl,
    )
    .await
    .unwrap();
    assert!(
        book_verifications::find(&pool, &key)
            .await
            .unwrap()
            .is_none(),
        "conflicting verified ISBNs must not become reusable merely because the provider ID matches"
    );
}

#[sqlx::test]
async fn the_same_verified_isbn_is_reusable_and_late_failures_do_not_erase_it(pool: PgPool) {
    let key = key();
    let name = name();
    let first = [edition("synthetic-isbn10", "0306406152")];
    let same = [edition("synthetic-isbn13", "9780306406157")];
    let ttl = Duration::from_secs(86400);
    book_verifications::record(&pool, &key, Status::Confirmed, Some(&name), &first, ttl)
        .await
        .unwrap();
    book_verifications::record(&pool, &key, Status::Confirmed, Some(&name), &same, ttl)
        .await
        .unwrap();
    book_verifications::record(&pool, &key, Status::SourceFailed, None, &[], ttl)
        .await
        .unwrap();
    let identity = book_verifications::find(&pool, &key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(identity.editions[0].book.source_id, "synthetic-isbn13");
    assert_eq!(identity.editions.len(), 1);
}

#[sqlx::test]
async fn records_are_scoped_by_identity_and_policy_and_expired_records_are_removed(pool: PgPool) {
    let key = key();
    let name = name();
    let editions = [edition("synthetic-first", "9780306406157")];
    let ttl = Duration::from_secs(86400);
    book_verifications::record(&pool, &key, Status::Confirmed, Some(&name), &editions, ttl)
        .await
        .unwrap();
    for other in [
        Key {
            author: "Other Author",
            ..key
        },
        Key {
            language: "en",
            ..key
        },
        Key {
            rules_version: "test-v2",
            ..key
        },
        Key {
            web_verified: false,
            ..key
        },
    ] {
        assert!(
            book_verifications::find(&pool, &other)
                .await
                .unwrap()
                .is_none()
        );
    }
    let variant = Key {
        title: "  合成書  ",
        author: " SYNTHETIC   AUTHOR ",
        ..key
    };
    assert!(
        book_verifications::find(&pool, &variant)
            .await
            .unwrap()
            .is_some()
    );
    sqlx::query("UPDATE book_verifications SET checked_at=clock_timestamp()-interval '2 days', expires_at=clock_timestamp()-interval '1 day'").execute(&pool).await.unwrap();
    assert!(
        book_verifications::find(&pool, &key)
            .await
            .unwrap()
            .is_none()
    );
    let alias = Key {
        title: "合成書的另一個原始提議",
        ..key
    };
    book_verifications::record(
        &pool,
        &alias,
        Status::Confirmed,
        Some(&name),
        &editions,
        ttl,
    )
    .await
    .unwrap();
    assert_eq!(book_verifications::purge_expired(&pool).await.unwrap(), 1);
    let valid = book_verifications::find(&pool, &alias)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(valid.editions[0].book.source_id, "synthetic-first");
    assert_eq!(valid.name.title, name.title);
}
