//! A clean close discards every memory-only branch whose protection lets
//! it be deleted, with every host record naming it: its name, the history
//! line it is and the bookmark it pins, so each name is free again after
//! reopening. A memory-only branch whose protection forbids deleting it
//! outlives the close, as a delete of it would be refused.

use crate::suite::fixture::cad;
use worth_query_decl::EntityId;
use worth_query_host::{
    BranchId, DurabilityPolicy, ForkGrantCeiling, HistoryStep, Home, RefusalKind, Session, MAIN,
};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};

use super::branch_lifecycle_rights::insert;
use super::fixture::{config, principal, Cad, OWNER};

/// The fixture's home, retaining one history line: a line still recorded
/// counts against it, and retention truncates a recorded line it culls.
fn retaining_one() -> HomeConfig {
    config().delivery(worth_query_open::DeliveryPolicy {
        recent_steps: 1,
        ..Default::default()
    })
}

/// A fresh home on `disk`, and its owner.
fn opened(disk: &RamDisk) -> (Home<Cad>, EntityId) {
    let (home, _) = cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(disk),
        retaining_one(),
    ))
    .open()
    .unwrap();
    let owner = principal(&home, "owner", OWNER);
    (home, owner)
}

/// Closes `home` cleanly and opens `disk` again.
fn closed_and_reopened(home: Home<Cad>, disk: &RamDisk) -> Home<Cad> {
    home.close().unwrap();
    drop(home);
    cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(disk),
        retaining_one(),
    ))
    .open()
    .unwrap()
    .0
}

/// A memory-only fork of main named `name`.
fn memory_only(session: &Session<Cad>, name: &str) -> BranchId {
    let ceiling = ForkGrantCeiling::inherit_all();
    let speculative = DurabilityPolicy::MemoryOnly;
    session.branches().fork(name, speculative, ceiling).unwrap()
}

/// A memory-only fork named `name` holding one commit of its own; the
/// session stays on it.
fn drafted(session: &Session<Cad>, name: &str) {
    let fork = memory_only(session, name);
    session.branches().switch(fork).unwrap();
    insert(session, name).unwrap();
}

#[test]
fn a_clean_close_discards_memory_only_forks_and_frees_their_names() {
    let disk = RamDisk::new();
    let (home, owner) = opened(&disk);
    {
        let session = home.session(owner).unwrap();
        drafted(&session, "scratch");
        session.branches().switch(MAIN).unwrap();
        session.branches().create("kept").unwrap();
        insert(&session, "durable").unwrap();
    }
    let home = closed_and_reopened(home, &disk);
    let session = home.session(owner).unwrap();
    let gone = session.branches().lookup("scratch").unwrap_err();
    assert_eq!(gone.kind(), RefusalKind::NotFound);
    session.branches().lookup("kept").unwrap();
    session.branches().create("scratch").unwrap();
}

#[test]
fn a_memory_only_fork_whose_protection_forbids_deleting_it_outlives_the_close() {
    let disk = RamDisk::new();
    let (home, owner) = opened(&disk);
    {
        let session = home.session(owner).unwrap();
        // `release/` branches are born forbidding deletion.
        memory_only(&session, "release/try");
        drafted(&session, "try");
    }
    let home = closed_and_reopened(home, &disk);
    let session = home.session(owner).unwrap();
    let kept = session.branches().lookup("release/try").unwrap();
    let protection = worth_query_ops::OpsHome::new(&home)
        .governance()
        .protection(kept)
        .unwrap();
    assert!(protection.forbids_delete());
    let gone = session.branches().lookup("try").unwrap_err();
    assert_eq!(gone.kind(), RefusalKind::NotFound);
}

#[test]
fn a_clean_close_forgets_the_history_lines_and_bookmarks_of_what_it_discards() {
    let disk = RamDisk::new();
    let (home, owner) = opened(&disk);
    let discarded = {
        let session = home.session(owner).unwrap();
        drafted(&session, "scratch");
        insert(&session, "second").unwrap();
        session
            .history()
            .bookmark(worth_query_host::BookmarkOp::Create("draft"))
            .unwrap();
        session
            .history()
            .undo(&session.branch_head().unwrap())
            .unwrap();
        let lines = session.history().lines().unwrap();
        assert_eq!(session.history().bookmarks().unwrap().len(), 1);
        lines[0].line()
    };
    let home = closed_and_reopened(home, &disk);
    let session = home.session(owner).unwrap();
    assert_eq!(session.history().lines().unwrap(), []);
    assert_eq!(session.history().bookmarks().unwrap(), []);
    session
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("draft"))
        .unwrap();
    let marks = session.history().bookmarks().unwrap();
    assert_eq!(
        marks.iter().map(|mark| mark.name()).collect::<Vec<_>>(),
        ["draft"]
    );
    // A line of main's own now fills the retention; a discarded line was
    // never truncated, so it does not answer as one.
    insert(&session, "on main").unwrap();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    let probed = session.history().checkout(discarded);
    assert!(
        !matches!(probed, Ok(HistoryStep::TruncatedBoundary)),
        "{probed:?}"
    );
}
