//! Committed batches survive a crash on directory and RAM media; gesture
//! work that was never adopted does not.

use worth_query_host::{FsMedia, RamDisk, RamMedia, ReadAccess};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::fixture::{config, open_on, part, principal, Part, EDITOR};

#[test]
fn durable_batches_survive_a_crash_and_unadopted_gestures_do_not() {
    let disk = RamDisk::new();
    let (bolt, editor) = {
        let home = open_on(RamMedia::new(&disk), config());
        let editor = principal(&home, "editor", EDITOR);
        let session = home.session(editor).unwrap();
        let (bolt, _) = session
            .batch()
            .unwrap()
            .run(|w| w.insert(part("bolt", 1, 1)))
            .unwrap();
        let gesture = session.begin_gesture().unwrap();
        gesture.batch().run(|w| w.set(bolt, Part::X, 99)).unwrap();
        std::mem::forget(gesture);
        (bolt, editor)
    };
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(editor).unwrap();
    assert_eq!(
        session
            .read(bolt)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(1)
    );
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
                .batch()
                .unwrap()
                .run(|w| w.insert(part("kept", 1, 1)))
                .unwrap()
                .0,
        )
    };
    let opening = {
        let home = open_on(RamMedia::new(&disk), config());
        home.media_counters().syncs()
    };
    {
        let plan = FaultPlan::crash_at(MediaOp::Sync, opening + 1, FaultEffect::CrashBefore);
        let home = open_on(RamMedia::with_faults(&disk, plan), config());
        let session = home.session(editor).unwrap();
        assert!(session
            .batch()
            .unwrap()
            .run(|w| w.insert(part("lost", 2, 2)))
            .is_err());
    }
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(editor).unwrap();
    assert!(session.exists(kept).unwrap());
    assert_eq!(
        session
            .query(super::fixture::PartsByName)
            .unwrap()
            .rows()
            .len(),
        1
    );
}

#[test]
fn a_directory_home_reopens_with_its_rows_names_and_history() {
    let dir = std::env::temp_dir().join(format!(
        "worth-query-host-{}-{}",
        std::process::id(),
        line!()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let (editor, bolt, branch) = {
        let home = open_on(FsMedia::open(&dir).unwrap(), config());
        let editor = principal(&home, "editor", EDITOR);
        let session = home.session(editor).unwrap();
        let (bolt, _) = session
            .batch()
            .unwrap()
            .summary("bolt")
            .run(|w| w.insert(part("bolt", 1, 1)))
            .unwrap();
        let branch = session.branches().create("review/bolt").unwrap();
        drop(session);
        home.close().unwrap();
        (editor, bolt, branch)
    };
    let home = open_on(FsMedia::open(&dir).unwrap(), config());
    let session = home.session(editor).unwrap();
    assert!(session.exists(bolt).unwrap());
    assert_eq!(
        session.branches().list("review/").unwrap(),
        [("review/bolt".to_owned(), branch)]
    );
    drop(session);
    home.close().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
