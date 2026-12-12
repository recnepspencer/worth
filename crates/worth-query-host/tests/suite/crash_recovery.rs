//! Committed batches survive a crash on directory and RAM media; gesture
//! work that was never adopted does not.

use worth_query_host::{Acted, FsMedia, RamDisk, RamMedia, Run};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::fixture::{config, open_on, part, principal, Edit, Part, EDITOR};

#[test]
fn durable_batches_survive_a_crash_and_unadopted_gestures_do_not() {
    let disk = RamDisk::new();
    let (bolt, editor) = {
        let home = open_on(RamMedia::new(&disk), config());
        let editor = principal(&home, "editor", EDITOR);
        let session = home.session(editor).unwrap();
        let (bolt, _) = session
            .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
                w.insert(part("bolt", 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
        let gesture = session.begin_gesture().unwrap();
        gesture
            .act::<Edit, _>(Run::Fresh, gesture.principal(), None, |w| {
                w.set(bolt, Part::X, 99)
            })
            .and_then(Acted::executed)
            .unwrap();
        std::mem::forget(gesture);
        (bolt, editor)
    };
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(editor).unwrap();
    assert_eq!(session.pin().unwrap().view(bolt).unwrap().x, 1);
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
                .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
                    w.insert(part("kept", 1, 1))
                })
                .and_then(Acted::executed)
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
            .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| w
                .insert(part("lost", 2, 2)))
            .and_then(Acted::executed)
            .is_err());
    }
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
        let error = worth_query_host::Home::<super::fixture::Cad>::open(media, config())
            .err()
            .expect("another process owns the writer lock");
        assert_eq!(error.spec().code, "STORE_WRITER_LOCKED");
        std::process::exit(41);
    }
    let home = open_on(media, config());
    let (editor, _) = home.governance().find_principal(b"editor").unwrap();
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
        let (bolt, _) = session
            .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
                w.summary("bolt");
                w.insert(part("bolt", 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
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
