use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::{
    WorthQueryApplicationHomeCloseOutcome, WorthQueryApplicationHomeCloseReport,
};

use super::*;

#[test]
fn checkpoint_reopen_allows_main_keyed_write() {
    directory_keyed_write("checkpoint-main", 1_000, true, false);
}

#[test]
fn checkpoint_reopen_allows_fork_keyed_write() {
    directory_keyed_write("checkpoint-fork", 1_000, true, true);
}

#[test]
fn wal_reopen_allows_main_keyed_write() {
    directory_keyed_write("wal-main", 5_000, false, false);
}

#[test]
fn wal_reopen_allows_fork_keyed_write() {
    directory_keyed_write("wal-fork", 5_000, false, true);
}

#[test]
fn memory_fork_allows_keyed_write() {
    let room = Stockroom::open(None, 0);
    populate(&room);
    edit_and_merge(&room, true);
}

fn directory_keyed_write(label: &str, unrelated: usize, checkpoint: bool, fork: bool) {
    let path = home_path(label);
    let room = Stockroom::open(Some(path.clone()), unrelated);
    populate(&room);
    if checkpoint {
        close_checkpoint(room);
    } else {
        assert_uncheckpointed_wal(&room);
        drop(room);
    }

    let room = Stockroom::open(Some(path.clone()), 0);
    edit_and_merge(&room, fork);
    close_checkpoint(room);

    let room = Stockroom::open(Some(path), 0);
    assert_eq!(room.on_hand(room.main(), "new-part"), 9);
    if fork {
        assert_eq!(room.on_hand(room.branch("tx/1"), "new-part"), 9);
    }
}

fn populate(room: &Stockroom) {
    room.edit(
        room.main(),
        "new-part",
        Edit::Stock {
            title: "New part".into(),
            on_hand: 6,
        },
    );
}

fn edit_and_merge(room: &Stockroom, fork: bool) {
    let main = room.main();
    let branch = if fork { room.cut(main, "tx/1") } else { main };
    room.edit(branch, "new-part", Edit::Receive(3));
    if fork {
        assert_eq!(room.on_hand(main, "new-part"), 6);
        room.merged(main, branch);
    }
    assert_eq!(room.on_hand(main, "new-part"), 9);
}

fn close_checkpoint(room: Stockroom) {
    let closed = room
        .home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    let WorthQueryApplicationHomeCloseReport::Directory(
        WorthQueryApplicationHomeCloseOutcome::Closed { checkpoint, .. },
    ) = closed.outcome()
    else {
        panic!("the Directory Home must close");
    };
    checkpoint
        .as_ref()
        .expect("close must publish a checkpoint");
    closed.reclaim();
}

fn assert_uncheckpointed_wal(room: &Stockroom) {
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let inspection = room
        .home
        .inspect_checkpoint(&ExecutionRequest::serial(&request))
        .unwrap();
    let native = inspection
        .journals
        .iter()
        .find(|journal| journal.name == "relational.canonical-commits")
        .expect("the Home tracks canonical WAL coverage");
    assert_eq!(native.covered, 0);
    assert!(native.head > 0);
}

/// Only `control` records the anchor movement, so the unique movement key is
/// certified empty on `main` and on every branch cut from it.
const ANCHOR: u64 = 9_000_000;

#[test]
fn replayed_reopen_keeps_an_empty_unique_key_absent_on_main_and_new_forks() {
    for cycles in [1, 2, 5] {
        let path = home_path(&format!("empty-key-replay-{cycles}"));
        let room = Stockroom::open(Some(path.clone()), 0);
        anchored_cycles(&room, cycles);
        assert_uncheckpointed_wal(&room);
        drop(room);

        let room = Stockroom::open(Some(path.clone()), 0);
        assert_anchor_only_on_control(&room, "tx/after-replay");
        close_checkpoint(room);

        // The replayed empty selection is checkpointed and restored again.
        let room = Stockroom::open(Some(path), 0);
        assert_anchor_only_on_control(&room, "tx/after-checkpoint");
    }
}

#[test]
fn checkpointed_reopen_keeps_an_empty_unique_key_absent_on_main_and_new_forks() {
    for cycles in [1, 2, 5] {
        let path = home_path(&format!("empty-key-checkpoint-{cycles}"));
        let room = Stockroom::open(Some(path.clone()), 0);
        anchored_cycles(&room, cycles);
        close_checkpoint(room);

        let room = Stockroom::open(Some(path), 0);
        assert_anchor_only_on_control(&room, "tx/after");
    }
}

/// Seed `main`, record the anchor on `control`, then land `cycles` forks of
/// `main` back onto it while `control` keeps committing.
fn anchored_cycles(room: &Stockroom, cycles: usize) {
    populate(room);
    let control = room.cut(room.main(), "control");
    room.edit_with_key(control, "new-part", Edit::Move(1), ANCHOR);
    for cycle in 0..cycles {
        room.edit(control, "new-part", Edit::Receive(1));
        let fork = room.cut(room.main(), &format!("tx/{cycle}"));
        assert_anchor_absent(room, fork);
        room.edit(fork, "new-part", Edit::Receive(1));
        room.merged(room.main(), fork);
    }
}

/// After a reopen the anchor still resolves on `control`, and `main` plus a
/// fork cut from it both refuse it as absent and accept keyed writes.
fn assert_anchor_only_on_control(room: &Stockroom, fork: &str) {
    let control = room.branch("control");
    room.edit(control, "new-part", Edit::UpdateMovement(anchor(), 2));
    let main = room.main();
    let before = room.on_hand(main, "new-part");
    assert_anchor_absent(room, main);
    room.edit(main, "new-part", Edit::Receive(1));
    let fork = room.cut(main, fork);
    assert_anchor_absent(room, fork);
    room.edit(fork, "new-part", Edit::Receive(1));
    room.merged(main, fork);
    assert_eq!(room.on_hand(room.main(), "new-part"), before + 2);
}

/// The anchor lookup on a branch without it must refuse as an unknown entity,
/// never as an unavailable equality index.
fn assert_anchor_absent(room: &Stockroom, branch: Branch) {
    static NEXT_KEY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let key = ANCHOR + NEXT_KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let refused = room
        .session()
        .on_branch(branch)
        .run_with_key(
            EditStock {
                sku: "new-part".to_owned(),
                by: key,
                edit: Edit::UpdateMovement(anchor(), 2),
            },
            &key,
        )
        .expect_err("the anchor is absent from this branch");
    let shown = format!("{refused:?}");
    assert!(
        shown.contains("UnknownEntity") && !shown.contains("EqualityIndexUnavailable"),
        "an empty unique key reads as absent: {shown}"
    );
}

fn anchor() -> String {
    format!("new-part-{ANCHOR}")
}
