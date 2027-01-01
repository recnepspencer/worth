//! Committed batches survive a crash on directory and RAM media; gesture
//! work that was never adopted does not.

use crate::suite::fixture::cad;
use worth_query_host::{Acted, Run, RunKey, SnapshotRead};
use worth_query_open::{FsMedia, RamDisk, RamMedia};
use worth_query_ops::OpsReadExt;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::fixture::{
    config, open_on, principal, text, Cad, CadOp, CadOps, EditCad, InsertPart, Part, EDITOR,
};

#[test]
fn durable_batches_survive_a_crash_and_unadopted_gestures_do_not() {
    crash_during_gesture(Flush::None);
}

#[test]
fn a_durable_commit_on_another_branch_cannot_resurrect_a_gesture() {
    crash_during_gesture(Flush::OtherCommit);
}

#[test]
fn a_checkpoint_cannot_resurrect_a_gesture() {
    crash_during_gesture(Flush::Checkpoint);
}

enum Flush {
    None,
    OtherCommit,
    Checkpoint,
}

fn crash_during_gesture(flush: Flush) {
    let disk = RamDisk::new();
    let (bolt, editor, parent, abandoned) = {
        let home = open_on(RamMedia::new(&disk), config());
        let editor = principal(&home, "editor", EDITOR);
        let session = home.session(editor).unwrap();
        let (bolt, _) = session
            .act(Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 1,
                y: 1,
            }))
            .and_then(Acted::executed)
            .unwrap();
        let parent = session.pin().unwrap().commit();
        let other = home.session(editor).unwrap();
        let branch = other.branches().create("review/bolt").unwrap();
        other.branches().switch(branch).unwrap();
        let gesture = session.begin_gesture().unwrap();
        gesture
            .act(Run::fresh(crate::suite::fixture::SetPartX {
                part: bolt,
                x: 99,
            }))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(gesture.pin().unwrap().view(bolt).unwrap().x, 99);
        match flush {
            Flush::None => {}
            Flush::OtherCommit => {
                other
                    .act(Run::fresh(crate::suite::fixture::SetPartX {
                        part: bolt,
                        x: 7,
                    }))
                    .and_then(Acted::executed)
                    .unwrap();
            }
            Flush::Checkpoint => {
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            }
        }
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .census()
                .unwrap()
                .workspace_gestures,
            1
        );
        let abandoned = gesture.current_branch().unwrap();
        std::mem::forget(gesture);
        (bolt, editor, parent, abandoned)
    };
    disk.crash();
    let (home, report) = cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(&disk),
        config(),
    ))
    .open()
    .unwrap();
    assert_eq!(report.from_checkpoint, matches!(flush, Flush::Checkpoint));
    let session = home.session(editor).unwrap();
    assert_eq!(session.pin().unwrap().commit(), parent);
    assert_eq!(session.pin().unwrap().view(bolt).unwrap().x, 1);
    let other = home.session(editor).unwrap();
    let branch = other.branches().lookup("review/bolt").unwrap();
    other.branches().switch(branch).unwrap();
    let expected = if matches!(flush, Flush::OtherCommit) {
        7
    } else {
        1
    };
    assert_eq!(other.pin().unwrap().view(bolt).unwrap().x, expected);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()
            .unwrap()
            .workspace_gestures,
        0
    );
    assert!(session.branches().switch(abandoned).is_err());
    let fresh = session.begin_gesture().unwrap();
    assert_eq!(fresh.pin().unwrap().commit(), parent);
    fresh.cancel().unwrap();
    drop((session, other));
    home.close().unwrap();
}

#[test]
fn a_crash_before_the_commit_sync_loses_only_that_commit() {
    let disk = RamDisk::new();
    let (editor, kept) = {
        let home = open_on(RamMedia::new(&disk), config());
        let editor = principal(&home, "editor", EDITOR);
        let session = home.session(editor).unwrap();
        (
            editor,
            session
                .act(Run::fresh(crate::suite::fixture::InsertPart {
                    scope: None,
                    name: crate::suite::fixture::text("kept"),
                    x: 1,
                    y: 1,
                }))
                .and_then(Acted::executed)
                .unwrap()
                .0,
        )
    };
    let opening = {
        let home = open_on(RamMedia::new(&disk), config());
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .file_syncs()
    };
    {
        let plan = FaultPlan::crash_at(MediaOp::Sync, opening + 1, FaultEffect::CrashBefore);
        let home = open_on(RamMedia::with_faults(&disk, plan), config());
        let session = home.session(editor).unwrap();
        // The clean reopen defers its epoch; reserving it syncs no WAL and
        // this home holds no blob segment, so the first sync is the record's.
        assert!(session
            .act(Run::fresh(InsertPart {
                scope: None,
                name: text("lost"),
                x: 2,
                y: 2,
            }))
            .and_then(Acted::executed)
            .is_err());
    }
    assert_eq!(disk.crashes(), 1);
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(editor).unwrap();
    assert!(session.pin().unwrap().exists(kept).unwrap());
    assert_eq!(
        session
            .pin()
            .unwrap()
            .query(super::fixture::PartsByName)
            .unwrap()
            .rows()
            .len(),
        1
    );
}

fn check_directory_in_child(path: std::ffi::OsString) -> ! {
    let media = FsMedia::open(path).unwrap();
    if std::env::var_os("WORTH_EXPECT_LOCKED").is_some() {
        let home = worth_query_open::HomeBuilder::<super::fixture::Cad>::new(media, config());
        let error = cad(home)
            .open()
            .err()
            .expect("another process owns the writer lock");
        assert_eq!(error.spec().code, "STORE_WRITER_LOCKED");
        std::process::exit(41);
    }
    let home = open_on(media, config());
    let (editor, _) = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"editor")
        .unwrap();
    let session = home.session(editor).unwrap();
    let parts = session
        .pin()
        .unwrap()
        .query(super::fixture::PartsByName)
        .unwrap();
    assert_eq!(parts.rows().len(), 1);
    assert_eq!(
        parts.rows()[0].value(Part::X).unwrap().present().unwrap(),
        1
    );
    assert_eq!(
        session.branches().list("review/").unwrap()[0].0,
        "review/bolt"
    );
    std::process::exit(42);
}

#[test]
fn a_directory_home_reopens_with_its_rows_names_and_history() {
    // Run the same public front door in a fresh process. Distinct exit
    // codes keep an unmatched libtest filter from passing either check.
    const CHILD: &str = "WORTH_DIRECTORY_HOME_CHILD";
    if let Some(path) = std::env::var_os(CHILD) {
        check_directory_in_child(path);
    }
    let dir = std::env::temp_dir().join(format!(
        "worth-query-host-{}-{}",
        std::process::id(),
        line!()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            "suite::crash_recovery::a_directory_home_reopens_with_its_rows_names_and_history",
        ])
        .env(CHILD, &dir);
    let (editor, bolt, branch) = {
        let home = open_on(FsMedia::open(&dir).unwrap(), config());
        let editor = principal(&home, "editor", EDITOR);
        let session = home.session(editor).unwrap();
        let (res, _) = session
            .act(Run::fresh(EditCad {
                batch: CadOps {
                    ops: vec![
                        CadOp::SetSummary { text: text("bolt") },
                        CadOp::InsertPart {
                            scope: None,
                            name: text("bolt"),
                            x: 1,
                            y: 1,
                            cost: None,
                            notes: None,
                        },
                    ],
                },
            }))
            .and_then(Acted::executed)
            .unwrap();
        let bolt = res.parts[0];
        let branch = session.branches().create("review/bolt").unwrap();
        child.env("WORTH_EXPECT_LOCKED", "1");
        assert_eq!(child.status().unwrap().code(), Some(41));
        drop(session);
        home.close().unwrap();
        (editor, bolt, branch)
    };
    child.env_remove("WORTH_EXPECT_LOCKED");
    assert_eq!(child.status().unwrap().code(), Some(42));
    let home = open_on(FsMedia::open(&dir).unwrap(), config());
    let session = home.session(editor).unwrap();
    assert!(session.pin().unwrap().exists(bolt).unwrap());
    assert_eq!(
        session.branches().list("review/").unwrap(),
        [("review/bolt".to_owned(), branch)]
    );
    drop(session);
    home.close().unwrap();
    drop(home);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failed_checkpoint_write_rejects_one_unassigned_commit_then_stops_the_driver() {
    let disk = RamDisk::new();
    let editor = {
        let home = open_on(RamMedia::new(&disk), config());
        principal(&home, "editor", EDITOR)
    };
    // Write #1 is the deferred incarnation's durable_tail; #2 is checkpoint's page write.
    let plan = FaultPlan::crash_at(MediaOp::Write, 2, FaultEffect::CrashBefore);
    let home = open_on(RamMedia::with_faults(&disk, plan), config());
    let session = home.session(editor).unwrap();
    let commit = || {
        session
            .act(Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("lost"),
                x: 2,
                y: 2,
            }))
            .and_then(Acted::executed)
            .unwrap_err()
    };
    assert!(worth_query_ops::OpsHome::new(&home).checkpoint().is_err());
    assert_eq!(disk.crashes(), 1);
    let first = commit();
    assert!(first.is_fatal(), "{first:?}");
    assert!(
        matches!(
            &first,
            __e if __e.code() == "STORE_CRASHED"),
        "{first:?}"
    );
    let next = commit();
    assert!(next.is_fatal(), "{next:?}");
    assert!(matches!(next, ref __e if __e.code() == "REL_POISONED"));
}

#[test]
fn a_failed_keyed_commit_is_told_as_the_home_failure_it_is() {
    let disk = RamDisk::new();
    let editor = {
        let home = open_on(RamMedia::new(&disk), config());
        principal(&home, "editor", EDITOR)
    };
    // Write #1 is the deferred incarnation's durable_tail; #2 is checkpoint's page write.
    let plan = FaultPlan::crash_at(MediaOp::Write, 2, FaultEffect::CrashBefore);
    let home = open_on(RamMedia::with_faults(&disk, plan), config());
    let session = home.session(editor).unwrap();
    let commit = |raw| {
        let key = RunKey::unbounded([raw; 32]).with_request([raw; 32]);
        session.act(
            Run::fresh(InsertPart {
                scope: None,
                name: text("lost"),
                x: 2,
                y: 2,
            })
            .with_request_key(key),
        )
    };
    assert!(worth_query_ops::OpsHome::new(&home).checkpoint().is_err());
    // A failed home refuses every caller alike: never withheld as an
    // answer that might have landed.
    let first = commit(1);
    assert!(
        matches!(
            &first,
            Err(__e) if __e.code() == "STORE_CRASHED"),
        "{first:?}"
    );
    let next = commit(2);
    assert!(
        matches!(&next, Err(__e) if __e.code() == "REL_POISONED"),
        "{next:?}"
    );
}

#[test]
fn a_corrupted_middle_posting_refuses_open_and_a_repaired_log_replays_without_callbacks() {
    use super::fixture::OWNER;
    use super::stock_ledger::world::{
        self, AddIssue, Lots, Postings, Reserved, SeedReceipt, SetBookYear,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    const WAL: &str = "wal/0000000000000001.wal";
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = world::open(&disk, config(), &calls);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, _), _) = s
        .act(Run::fresh(SeedReceipt { number: 1 }))
        .and_then(Acted::executed)
        .unwrap();
    let start = disk.contents(WAL).unwrap().len();
    s.act(Run::fresh(AddIssue {
        book,
        number: 1,
        count: 1,
        bound: false,
    }))
    .unwrap();
    let bytes = disk.contents(WAL).unwrap();
    let offset = usize::midpoint(start, bytes.len());
    s.act(Run::fresh(SetBookYear { book, year: 2027 })).unwrap();
    let head = s.pin().unwrap().commit();
    drop((s, home));
    disk.crash();
    assert!(disk.corrupt(WAL, offset, &[bytes[offset] ^ 1]));
    for _ in 0..2 {
        let result = world::try_open(RamMedia::new(&disk), config(), &calls);
        assert!(
            matches!(&result,Err(__e) if __e.code() == "STORE_CORRUPT"),
            "{:?}",
            result.err()
        );
    }
    assert!(disk.corrupt(WAL, offset, &[bytes[offset]]));
    let home = world::open(&disk, config(), &calls);
    let pin = home.session(who).unwrap().pin().unwrap();
    assert_eq!(pin.commit(), head);
    let lot = pin.query(Lots).unwrap().rows()[0].id().unwrap();
    let posting = pin.query(Postings).unwrap().rows()[0].id().unwrap();
    assert!(pin.edge::<Reserved>(posting, lot).unwrap());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
