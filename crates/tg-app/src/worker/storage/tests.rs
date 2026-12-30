//! Worker cache maintenance with a synthetic clock and in-memory file totals.

use super::*;
use crate::persist::StorageLimit::{Gib1, Gib2, Gib5};
use crate::{mock::MockTg, UserAction};
use tokio::sync::mpsc;

async fn complete(worker: &mut Worker<MockTg>, now: Instant) {
    let outcome = worker
        .storage
        .jobs
        .join_next()
        .await
        .expect("one storage job");
    worker.finish_storage(outcome, now);
}

#[tokio::test]
async fn storage_worker_delivers_one_completion_for_repeated_clear_requests() {
    let mock = MockTg::new();
    let (tx, rx) = mpsc::unbounded_channel();
    let (out, mut deltas) = mpsc::unbounded_channel();
    let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
    tx.send(UserAction::ClearCache).expect("first click");
    tx.send(UserAction::ClearCache).expect("second click");
    tx.send(UserAction::ToggleEmoji).expect("unrelated action");
    let replay = async {
        assert_eq!(deltas.recv().await, Some(Delta::EmojiToggle));
        assert_eq!(deltas.recv().await, Some(Delta::CacheCleared));
        assert!(matches!(deltas.recv().await, Some(Delta::Toast(_))));
    };
    tokio::select! {
        () = worker.run() => panic!("worker stopped"),
        () = replay => {},
        () = tokio::time::sleep(Duration::from_secs(2)) => panic!("missing confirmation"),
    }
    assert!(worker.storage.jobs.is_empty());
}

#[tokio::test]
async fn storage_logout_drops_pending_cache_results() {
    let mock = MockTg::new();
    let (_tx, rx) = mpsc::unbounded_channel();
    let (out, mut deltas) = mpsc::unbounded_channel();
    let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
    worker.bootstrap().await;
    worker.handle(UserAction::ClearCache).await;
    assert_eq!(worker.storage.jobs.len(), 1);
    worker.handle(UserAction::Logout).await;
    worker.storage_tick(Instant::now() + Duration::from_secs(86400));
    assert!(worker.storage.jobs.is_empty());
    while let Ok(delta) = deltas.try_recv() {
        assert_ne!(delta, Delta::CacheCleared);
    }
}

#[tokio::test]
async fn storage_checks_the_latest_target_and_limits_repeated_full_scans() {
    let mock = MockTg::new();
    let (_tx, rx) = mpsc::unbounded_channel();
    let (out, _) = mpsc::unbounded_channel();
    let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
    worker.handle(UserAction::SetStorageLimit(Gib2)).await;
    worker.bootstrap().await;
    let first = Instant::now() + Duration::from_secs(60);
    let check = Duration::from_secs(300);
    worker.storage_tick(first - Duration::from_secs(1));
    assert!(worker.storage.jobs.is_empty());
    worker.storage_tick(first);
    complete(&mut worker, first).await;
    assert_eq!(mock.optimize_calls(), [Gib2]);

    mock.set_file_bytes(Some(Gib2.bytes() - 1));
    worker.storage_tick(first + check);
    complete(&mut worker, first + check).await;
    assert!(worker.storage.jobs.is_empty());
    mock.set_file_bytes(Some(Gib2.bytes()));
    worker.storage_tick(first + check * 2);
    worker.handle(UserAction::SetStorageLimit(Gib5)).await;
    complete(&mut worker, first + check * 2).await;
    assert!(
        worker.storage.jobs.is_empty(),
        "raised the limit during the check"
    );

    worker.handle(UserAction::SetStorageLimit(Gib2)).await;
    let crossed = first + check * 3;
    worker.storage_tick(crossed);
    worker.storage_tick(crossed);
    assert_eq!(worker.storage.jobs.len(), 1);
    complete(&mut worker, crossed).await;
    complete(&mut worker, crossed).await;
    assert_eq!(mock.optimize_calls(), [Gib2, Gib2]);
    worker.storage_tick(crossed + check);
    assert!(
        worker.storage.jobs.is_empty(),
        "protected files may remain above target"
    );
    let later = crossed + Duration::from_secs(3600);
    worker.storage_tick(later);
    complete(&mut worker, later).await;
    complete(&mut worker, later).await;
    assert_eq!(mock.optimize_calls(), [Gib2, Gib2, Gib2]);
}

#[tokio::test]
async fn storage_estimate_failure_preserves_expiry_and_manual_clear_has_priority() {
    let mock = MockTg::new();
    let (_tx, rx) = mpsc::unbounded_channel();
    let (out, mut deltas) = mpsc::unbounded_channel();
    let mut worker = Worker::new(mock.clone(), mock.subscribe(), rx, out);
    worker.bootstrap().await;
    let first = Instant::now() + Duration::from_secs(60);
    worker.storage_tick(first);
    complete(&mut worker, first).await;
    mock.set_file_bytes(None);
    let check = first + Duration::from_secs(300);
    worker.storage_tick(check);
    complete(&mut worker, check).await;
    assert!(worker.storage.jobs.is_empty());
    let expiry = first + Duration::from_secs(6 * 3600);
    worker.storage_tick(expiry);
    complete(&mut worker, expiry).await;
    assert_eq!(mock.optimize_calls(), [Gib1, Gib1]);

    mock.set_file_bytes(Some(Gib5.bytes()));
    let over = expiry + Duration::from_secs(300);
    worker.storage_tick(over);
    worker.handle(UserAction::ClearCache).await;
    worker.handle(UserAction::ClearCache).await;
    assert_eq!(worker.storage.jobs.len(), 1);
    complete(&mut worker, over).await;
    complete(&mut worker, over).await;
    assert!(worker.storage.jobs.is_empty());
    assert_eq!(mock.optimize_calls(), [Gib1, Gib1]);
    let mut cleared = 0;
    while let Ok(delta) = deltas.try_recv() {
        cleared += usize::from(delta == Delta::CacheCleared);
    }
    assert_eq!(cleared, 1);
}
