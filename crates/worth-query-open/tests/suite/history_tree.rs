//! The history tree: an edit after undo stays on its branch while the
//! undone future survives on its own line; redo asks for a choice when
//! futures branch; lines and bookmarks switch in O(1) without moving any
//! head; lines past `RecentSteps(n)` are deleted and answer a truncated
//! boundary, even on a branch that forbids deletion; listings and
//! bookmark lookups show only readable lines; one
//! user's undo never freezes a shared branch for another; and moving
//! history needs the same rights as writing.

use worth_query_decl::{BranchProtection, EntityRef};
use worth_query_host::{Acted, HistoryStep, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, editor_home, open_on, principal, Cad, Part, EDITOR, VIEWER};

fn head_y(session: &Session<Cad>, part: EntityRef<Part>) -> i64 {
    session.pin().unwrap().view(part).unwrap().y
}

fn set_y(session: &Session<Cad>, part: EntityRef<Part>, y: i64) {
    session
        .act(Run::fresh(crate::suite::fixture::SetPartY { part, y }))
        .and_then(Acted::executed)
        .unwrap();
}

fn bolt(session: &Session<Cad>) -> EntityRef<Part> {
    let (bolt, _) = session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    bolt
}

#[test]
fn an_edit_after_undo_stays_on_the_branch_and_the_undone_future_keeps_a_line() {
    let (_home, session) = editor_home();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    set_y(&session, bolt, 2);
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(head_y(&session, bolt), 0);
    set_y(&session, bolt, 7);
    assert_eq!(
        session.current_branch().unwrap(),
        MAIN,
        "the edit stays on main"
    );
    assert_eq!(head_y(&session, bolt), 7);
    let kept = (session.history().lines().unwrap().into_iter())
        .find(|line| line.parent() == MAIN)
        .expect("the undone future keeps a line")
        .line();
    session.history().checkout(kept).unwrap();
    assert_eq!(head_y(&session, bolt), 2, "the undone future survives");
    session.history().checkout(MAIN).unwrap();
    assert_eq!(head_y(&session, bolt), 7);
}

mod futures;
mod gesture_history;

#[test]
fn undoing_a_future_a_line_already_keeps_opens_no_other_line() {
    let (_home, session) = editor_home();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    let history = &session;
    let lines = || history.history().lines().unwrap();
    history
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    let kept = lines();
    assert_eq!(kept.len(), 1);
    history
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap();
    history
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(lines(), kept, "undone, redone and undone again");
    history
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(lines(), kept, "undone further");
}

#[test]
fn redo_asks_to_choose_when_two_lines_wait_at_one_head() {
    let (_home, session) = editor_home();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    set_y(&session, bolt, 7);
    let kept = (session.history().lines().unwrap().into_iter())
        .find(|line| line.parent() == MAIN)
        .unwrap()
        .line();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    session.history().checkout(kept).unwrap();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(head_y(&session, bolt), 0);
    let HistoryStep::ChoiceRequired(choices) = session
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap()
    else {
        panic!("two futures wait at the head")
    };
    assert_eq!(choices.len(), 2, "each future once: {choices:?}");
    assert!(
        choices.contains(&kept) && choices.contains(&MAIN),
        "{choices:?}"
    );
    let moved = session
        .history()
        .redo_line(&session.branch_head().unwrap(), MAIN)
        .unwrap();
    assert_eq!(session.current_branch().unwrap(), MAIN);
    assert_eq!(head_y(&session, bolt), 7);
    assert_eq!(
        moved,
        HistoryStep::Moved {
            line: MAIN,
            head: session.branch_head().unwrap(),
            selected: true,
        }
    );
    let stale_head = session.branch_head().unwrap();
    session.history().checkout(kept).unwrap();
    let from = session.branch_head().unwrap();
    assert!(matches!(
        session.history().redo_line(&stale_head, MAIN),
        Err(ref __e) if __e.code() == "REL_HEAD_MOVED"
    ));
    assert_eq!(session.branch_head().unwrap(), from);
    session.history().redo_line(&from, kept).unwrap();
    assert_eq!(head_y(&session, bolt), 1);
}

#[test]
fn one_users_undo_never_freezes_the_shared_branch_for_another() {
    let (home, first) = editor_home();
    let second = home.session(principal(&home, "second", EDITOR)).unwrap();
    let bolt = bolt(&first);
    set_y(&first, bolt, 1);
    first.history().undo(&first.branch_head().unwrap()).unwrap();
    set_y(&second, bolt, 5);
    assert_eq!(second.current_branch().unwrap(), MAIN);
    assert_eq!(first.current_branch().unwrap(), MAIN);
    assert_eq!(head_y(&first, bolt), 5, "both edit one shared main");
}

#[test]
fn bookmarks_are_listed_and_return_to_their_commit_without_being_consumed() {
    let (_home, session) = editor_home();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    session
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("drilled"))
        .map(drop)
        .unwrap();
    assert!(matches!(
        session.history().bookmark(worth_query_host::BookmarkOp::Create("drilled")).map(drop),
        Err(ref e) if e.code() == "HOST_BRANCH_NAME_TAKEN"));
    set_y(&session, bolt, 2);
    set_y(&session, bolt, 3);
    let marks = session.history().bookmarks().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].name(), "drilled");
    let Some(HistoryStep::Selected { head, .. }) = session
        .history()
        .bookmark(worth_query_host::BookmarkOp::Goto("drilled"))
        .unwrap()
    else {
        panic!("reachable")
    };
    assert_eq!(head.head(), marks[0].commit());
    assert_eq!(head.head(), session.pin().unwrap().commit());
    assert_eq!(head_y(&session, bolt), 1);
    set_y(&session, bolt, 9);
    session
        .history()
        .bookmark(worth_query_host::BookmarkOp::Goto("drilled"))
        .unwrap();
    assert_eq!(
        head_y(&session, bolt),
        1,
        "an edit after goto leaves the mark"
    );
    session.history().checkout(MAIN).unwrap();
    assert_eq!(head_y(&session, bolt), 3, "going to a mark moves no head");
    session
        .history()
        .bookmark(worth_query_host::BookmarkOp::Remove("drilled"))
        .unwrap();
    assert!(session.history().bookmarks().unwrap().is_empty());
    assert!(matches!(
        session.history().bookmark(worth_query_host::BookmarkOp::Goto("drilled")),
        Err(ref e) if e.code() == "HOST_UNKNOWN_BOOKMARK"));
}

#[test]
fn lines_past_recent_steps_are_deleted_with_their_records_and_answer_a_truncated_boundary() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    let mut first = None;
    for y in 10..20 {
        session
            .history()
            .undo(&session.branch_head().unwrap())
            .unwrap();
        first = first.or_else(|| session.history().lines().unwrap().first().map(|l| l.line()));
        set_y(&session, bolt, y);
        let live = session.history().lines().unwrap();
        assert!(live.len() <= 1, "retention keeps one line: {live:?}");
    }
    let first = first.expect("the first undo kept a line");
    assert!(session
        .history()
        .lines()
        .unwrap()
        .iter()
        .all(|line| line.line() != first));
    assert!(
        session.branches().switch(first).is_err(),
        "its branch is deleted"
    );
    assert_eq!(
        session.history().checkout(first).unwrap(),
        HistoryStep::TruncatedBoundary
    );
    let stranger = home
        .session(
            home.govern(|tx| tx.set_principal(b"stranger", true))
                .unwrap()
                .0,
        )
        .unwrap();
    let probed = stranger.history().checkout(first);
    assert!(
        matches!(probed, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{probed:?}"
    );
    assert_eq!(head_y(&session, bolt), 19);
}

#[test]
fn a_branch_forbidding_deletion_still_prunes_its_lines_and_removes_its_bookmarks() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&session);
    (worth_query_ops::OpsHome::new(&home).governance())
        .protect(MAIN, BranchProtection::open().forbid_delete())
        .unwrap();
    set_y(&session, bolt, 1);
    for y in 10..15 {
        session
            .history()
            .undo(&session.branch_head().unwrap())
            .unwrap();
        set_y(&session, bolt, y);
        let live = session.history().lines().unwrap();
        assert!(live.len() <= 1, "retention keeps one line: {live:?}");
    }
    session
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("kept"))
        .map(drop)
        .unwrap();
    session
        .history()
        .bookmark(worth_query_host::BookmarkOp::Remove("kept"))
        .unwrap();
    assert!(session.history().bookmarks().unwrap().is_empty());
    let main = session.branches().protection(MAIN).unwrap();
    assert!(main.forbids_delete(), "the branch itself stays protected");
}

#[test]
fn lines_bookmarks_and_redo_choices_list_only_what_the_principal_may_read() {
    let (home, editor) = editor_home();
    let bolt = bolt(&editor);
    set_y(&editor, bolt, 1);
    editor
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("drilled"))
        .map(drop)
        .unwrap();
    set_y(&editor, bolt, 2);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert!(!editor.history().lines().unwrap().is_empty());
    let current = editor.branch_head().unwrap();
    assert!(!editor.history().futures(&current).unwrap().is_empty());
    let stranger = home
        .session(
            home.govern(|tx| tx.set_principal(b"stranger", true))
                .unwrap()
                .0,
        )
        .unwrap();
    assert!(stranger.history().lines().unwrap().is_empty());
    assert!(stranger.history().bookmarks().unwrap().is_empty());
    assert!(stranger.history().futures(&current).unwrap().is_empty());
}

#[test]
fn a_reader_without_write_cannot_move_history_or_bookmark() {
    let (home, editor) = editor_home();
    let bolt = bolt(&editor);
    set_y(&editor, bolt, 1);
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    for refused in [
        viewer
            .history()
            .undo(&viewer.branch_head().unwrap())
            .map(|_| ()),
        viewer
            .history()
            .bookmark(worth_query_host::BookmarkOp::Create("mine"))
            .map(drop),
        viewer.begin_gesture().map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
            "{refused:?}"
        );
    }
    assert_eq!(head_y(&editor, bolt), 1);
}

#[test]
fn a_branch_forbidding_direct_writes_refuses_undo_and_gestures() {
    let (home, editor) = editor_home();
    let bolt = bolt(&editor);
    set_y(&editor, bolt, 1);
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, BranchProtection::open().forbid_direct_writes())
        .unwrap();
    for refused in [
        editor
            .history()
            .undo(&editor.branch_head().unwrap())
            .map(|_| ()),
        editor.begin_gesture().map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
            "{refused:?}"
        );
    }
    assert_eq!(head_y(&editor, bolt), 1);
}

#[test]
fn a_principal_without_read_on_a_line_neither_checks_it_out_nor_follows_its_bookmark() {
    let (home, editor) = editor_home();
    let bolt = bolt(&editor);
    set_y(&editor, bolt, 1);
    editor
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("before"))
        .map(drop)
        .unwrap();
    let stranger = home
        .session(
            home.govern(|tx| tx.set_principal(b"stranger", true))
                .unwrap()
                .0,
        )
        .unwrap();
    let refused = stranger.history().checkout(MAIN).map(|_| ());
    assert!(
        matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{refused:?}"
    );
    for hidden in [
        stranger
            .history()
            .bookmark(worth_query_host::BookmarkOp::Goto("before"))
            .map(|_| ()),
        stranger
            .history()
            .bookmark(worth_query_host::BookmarkOp::Remove("before"))
            .map(|_| ()),
    ] {
        let unknown = stranger
            .history()
            .bookmark(worth_query_host::BookmarkOp::Goto("never"))
            .map(|_| ());
        assert_eq!(
            format!("{hidden:?}"),
            format!("{unknown:?}"),
            "a hidden bookmark reads as unknown"
        );
    }
    assert_eq!(
        editor.history().bookmarks().unwrap().len(),
        1,
        "the refusals remove nothing"
    );
    assert_eq!(
        stranger.current_branch().unwrap(),
        MAIN,
        "a refusal moves no session"
    );
}

mod retention;
