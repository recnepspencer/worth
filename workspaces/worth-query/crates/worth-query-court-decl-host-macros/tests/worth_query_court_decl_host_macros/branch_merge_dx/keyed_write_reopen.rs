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
