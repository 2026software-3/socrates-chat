use std::sync::Arc;

use uuid::Uuid;

use super::{MaintenanceFlag, RetryJobs, TEXT_LIMIT, TRANSLATION_LIMIT};

#[tokio::test]
async fn stale_read_does_not_overwrite_newer_set() {
    let flag = MaintenanceFlag::default();
    let (release, gate) = tokio::sync::oneshot::channel::<()>();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();

    let read = flag.is_on_with(|| async {
        started_tx.send(()).unwrap();
        gate.await.unwrap();
        Some(false)
    });
    let interleave = async {
        started_rx.await.unwrap();
        flag.set(true);
        release.send(()).unwrap();
    };
    let (_, ()) = tokio::join!(read, interleave);

    assert!(flag.is_on_with(|| async { None }).await);
}

#[test]
fn text_limit_messages_state_their_own_limit() {
    for limit in [TEXT_LIMIT, TRANSLATION_LIMIT] {
        assert!(
            limit.message.contains(&limit.max_chars.to_string()),
            "{} 沒寫出上限 {}",
            limit.message,
            limit.max_chars
        );
    }
    assert_ne!(TEXT_LIMIT.max_chars, TRANSLATION_LIMIT.max_chars);
}

#[test]
fn a_retry_refused_while_one_is_finishing_is_rerun() {
    let jobs = Arc::new(RetryJobs::default());
    let id = Uuid::new_v4();
    let mut guard = jobs.start(id).expect("第一次排程");

    assert!(!guard.release_or_rerun());
    let mut guard = jobs.start(id).expect("釋放後可以再排");

    assert!(jobs.start(id).is_none());
    assert!(jobs.start(id).is_none());
    assert!(guard.release_or_rerun(), "被拒絕的排程要讓現有重試再跑一輪");
    assert!(!guard.release_or_rerun());
    drop(guard);
    assert!(jobs.start(id).is_some());
}

#[test]
fn dropping_a_released_guard_keeps_a_newer_registration() {
    let jobs = Arc::new(RetryJobs::default());
    let id = Uuid::new_v4();
    let mut old = jobs.start(id).unwrap();
    assert!(!old.release_or_rerun());
    let _new = jobs.start(id).unwrap();
    drop(old);
    assert!(jobs.start(id).is_none(), "新排的重試仍在登記中");
}
