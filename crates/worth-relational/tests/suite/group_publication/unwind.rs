//! Completed cuts retain their receipts and delivery obligations when a
//! later media call or an unrelated subscriber unwinds.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::suite::fixture::NODE;
use worth_relational::no_record;
use worth_store::{SharedCachePool, StorageBudgetEnvelope};

#[test]
fn strict_commit_during_unrelated_unwind_leads_a_group_and_answers_its_follower() {
    struct CommitOnDrop<'a>(&'a Home, Option<Tx>, &'a mut Option<CommitOutcome>);

    impl Drop for CommitOnDrop<'_> {
        fn drop(&mut self) {
            *self.2 = self.1.take().map(|tx| self.0.commit(tx, None));
        }
    }

    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let lead = pause(&home, &gate);
    let mut tx = home.begin(MAIN, None).unwrap();
    label(&mut tx, "cleanup", 1);
    let owner = home.clone();
    let mut cleanup = spawn(move || {
        let mut result = None;
        let failed = catch_unwind(AssertUnwindSafe(|| {
            let _cleanup = CommitOnDrop(&owner, Some(tx), &mut result);
            panic!("application failed");
        }));
        assert!(failed.is_err());
        result.unwrap()
    });
    await_admission(&home, 0, &mut cleanup);
    let mut tx = home.begin(MAIN, None).unwrap();
    label(&mut tx, "follower", 2);
    let follower = enqueue(&home, tx);
    gate.release();
    let start = lead.finish("leader").into_result().unwrap().lsn();
    for (i, worker) in [cleanup, follower].into_iter().enumerate() {
        let receipt = worker.finish("group member").into_result().unwrap();
        assert_eq!(receipt.lsn(), start + 1 + i as u64);
    }
    home.act(MAIN, |tx| Ok(label(tx, "after", 3))).unwrap();
    home.close(no_record).unwrap();
}

fn interrupted_leader(home: &Home, tx: Tx) -> Running<bool> {
    let owner = home.clone();
    let mut next =
        spawn(move || catch_unwind(AssertUnwindSafe(|| owner.commit(tx, None))).is_err());
    await_admission(home, 0, &mut next);
    next
}

#[test]
fn later_append_panic_preserves_the_first_cuts_receipt_and_posture_wake() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::Manifest, &gate);
    let home = Home::open_shared(media.clone(), schema(), config(&clock()))
        .unwrap()
        .0;
    let subject = fixture(&home)[0];
    // Park on a renewal so only the principal change arms the callback.
    let tx = renewal(&home, subject);
    gate.arm();
    let owner = home.clone();
    let lead = spawn(move || owner.commit(tx, None));
    gate.await_parked();
    let watch = home.watch_posture();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    watch
        .on_dirty(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();

    let mut first = home.begin(MAIN, None).unwrap();
    let row = label(&mut first, "durable", 1);
    let next = interrupted_leader(&home, first);
    let mut change = home.begin(MAIN, None).unwrap();
    let actor = principal(93);
    change.set_principal(actor, true).unwrap();
    let follower = enqueue(&home, change);
    let mut last = home.begin(MAIN, None).unwrap();
    let absent = last.create(NODE, 0, SCOPE).unwrap();
    for _ in 0..256 {
        last.create(NODE, 0, SCOPE).unwrap();
    }
    let interrupted = enqueue(&home, last);
    media.before_panic.arm();
    media.panic_on_wal_append(2);
    gate.release();
    let start = lead.finish("renewal").into_result().unwrap().lsn();
    media.before_panic.await_parked();
    // The first receipt must be available before the next append returns.
    let receipt = follower
        .finish("already durable follower")
        .into_result()
        .unwrap();
    assert_eq!(receipt.lsn(), start + 2);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    media.before_panic.release();
    assert!(next.finish("interrupted second append"));
    assert!(matches!(
        interrupted.finish("second cut"),
        CommitOutcome::Indeterminate(Error::Poisoned)
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let (changes, missed) = watch.poll().unwrap();
    assert_eq!(
        (changes.len(), missed, changes[0].lsn),
        (1, 0, receipt.lsn())
    );
    let verify = |home: &Home| {
        let mut tx = home.begin(MAIN, None).unwrap();
        assert!(tx.exists(row).unwrap());
        assert!(tx.principal_registered(actor).unwrap());
        assert!(!tx.exists(absent).unwrap());
    };
    verify(&home);
    drop(watch);
    media.power_loss(&disk);
    drop(home);
    drop(media);
    let again = Home::open(RamMedia::new(&disk), schema(), config(&clock()))
        .unwrap()
        .0;
    verify(&again);
}

#[test]
fn close_refuses_after_wal_panic_with_or_without_a_tail_reservation() {
    for spill in [false, true] {
        let media = GatedMedia::new(&RamDisk::new(), Gated::WalAppend, &Arc::default());
        let mut cfg = config(&clock());
        if spill {
            let budget = StorageBudgetEnvelope::new(64 << 20, 16 << 20, 16 << 20, 0).unwrap();
            cfg = cfg.cache_pool(SharedCachePool::new(budget));
        }
        let home = Home::open_shared(media.clone(), schema(), cfg).unwrap().0;
        let mut tx = home.begin(MAIN, None).unwrap();
        label(&mut tx, "never shown", 1);
        media.panic_on_wal_append(1);
        let owner = home.clone();
        let failed =
            spawn(move || catch_unwind(AssertUnwindSafe(|| owner.commit(tx, None))).is_err());
        assert!(failed.finish("append panic"));
        let close = spawn(move || home.close(no_record));
        assert!(matches!(
            close.finish("poisoned close"),
            Err(Error::Poisoned)
        ));
    }
}

#[test]
fn a_panicking_window_cannot_strand_a_later_commits_subscriber() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read]);
    let a = home.subscribe_range(MAIN, actor, LABEL, 1, (1, 1)).unwrap();
    let b = home.subscribe_range(MAIN, actor, LABEL, 1, (2, 2)).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    a.on_dirty(|| panic!("first subscriber")).unwrap();
    b.on_dirty(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    let lead = pause(&home, &gate);
    let before = home.store().media_counters();
    let mut first = home.begin(MAIN, None).unwrap();
    label(&mut first, "a", 1);
    let next = interrupted_leader(&home, first);
    let mut second = home.begin(MAIN, None).unwrap();
    label(&mut second, "b", 2);
    let follower = enqueue(&home, second);
    gate.release();
    assert!(lead.finish("leader").is_committed());
    assert!(next.finish("panicking callback"));
    let receipt = follower.finish("follower").into_result().unwrap();
    assert_eq!(home.store().media_counters().since(&before).full_syncs, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let (changes, missed) = told(&b);
    assert_eq!(
        (changes.len(), missed, changes[0].commit),
        (1, 0, receipt.commit())
    );
}
