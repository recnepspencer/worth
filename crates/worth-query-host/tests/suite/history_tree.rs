//! The history tree: an edit after undo stays on its branch while the
//! undone future survives on its own line; redo asks for a choice when
//! futures branch; lines and bookmarks switch in O(1) without moving any
//! head; lines past `RecentSteps(n)` are deleted and answer a truncated
//! boundary, even on a branch that forbids deletion; listings and
//! bookmark lookups show only readable lines; one
//! user's undo never freezes a shared branch for another; and moving
//! history needs the same rights as writing.

use worth_query_decl::EntityRef;
use worth_query_host::{
    Acted, BranchProtection, Error, HistoryStep, RamDisk, RamMedia, Run, Session, MAIN,
};

use super::fixture::{
    config, editor_home, open_on, part, principal, Cad, Edit, Part, EDITOR, VIEWER,
};

fn head_y(session: &Session<Cad>, part: EntityRef<Part>) -> i64 {
    session.pin().unwrap().view(part).unwrap().y
}

fn set_y(session: &Session<Cad>, part: EntityRef<Part>, y: i64) {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.set(part, Part::Y, y)
        })
        .and_then(Acted::executed)
        .unwrap();
}

fn bolt(session: &Session<Cad>) -> EntityRef<Part> {
    let (bolt, _) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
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
    session.history().undo().unwrap();
    session.history().undo().unwrap();
    assert_eq!(head_y(&session, bolt), 0);
    set_y(&session, bolt, 7);
    assert_eq!(session.branch().unwrap(), MAIN, "the edit stays on main");
    assert_eq!(head_y(&session, bolt), 7);
    let kept = (session.history().lines().unwrap().into_iter())
        .find(|line| line.parent() == MAIN)
        .expect("the undone future keeps a line")
        .line();
    session.history().checkout_history(kept).unwrap();
    assert_eq!(head_y(&session, bolt), 2, "the undone future survives");
    session.history().checkout_history(MAIN).unwrap();
    assert_eq!(head_y(&session, bolt), 7);
}

mod futures;

#[test]
fn undoing_a_future_a_line_already_keeps_opens_no_other_line() {
    let (_home, session) = editor_home();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    let history = session.history();
    let lines = || history.lines().unwrap();
    history.undo().unwrap();
    let kept = lines();
    assert_eq!(kept.len(), 1);
    history.redo().unwrap();
    history.undo().unwrap();
    assert_eq!(lines(), kept, "undone, redone and undone again");
    history.undo().unwrap();
    assert_eq!(lines(), kept, "undone further");
}

#[test]
fn redo_asks_to_choose_when_two_lines_wait_at_one_head() {
    let (_home, session) = editor_home();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    session.history().undo().unwrap();
    set_y(&session, bolt, 7);
    let kept = (session.history().lines().unwrap().into_iter())
        .find(|line| line.parent() == MAIN)
        .unwrap()
        .line();
    session.history().undo().unwrap();
    session.history().checkout_history(kept).unwrap();
    session.history().undo().unwrap();
    assert_eq!(head_y(&session, bolt), 0);
    let HistoryStep::ChoiceRequired(choices) = session.history().redo().unwrap() else {
        panic!("two futures wait at the head")
    };
    assert_eq!(choices.len(), 2, "each future once: {choices:?}");
    assert!(
        choices.contains(&kept) && choices.contains(&MAIN),
        "{choices:?}"
    );
    session.history().redo_to(MAIN).unwrap();
    assert_eq!(session.branch().unwrap(), MAIN);
    assert_eq!(head_y(&session, bolt), 7);
    session.history().checkout_history(kept).unwrap();
    session.history().redo_to(kept).unwrap();
    assert_eq!(head_y(&session, bolt), 1);
}

#[test]
fn one_users_undo_never_freezes_the_shared_branch_for_another() {
    let (home, first) = editor_home();
    let second = home.session(principal(&home, "second", EDITOR)).unwrap();
    let bolt = bolt(&first);
    set_y(&first, bolt, 1);
    first.history().undo().unwrap();
    set_y(&second, bolt, 5);
    assert_eq!(second.branch().unwrap(), MAIN);
    assert_eq!(first.branch().unwrap(), MAIN);
    assert_eq!(head_y(&first, bolt), 5, "both edit one shared main");
}

#[test]
fn bookmarks_are_listed_and_return_to_their_commit_without_being_consumed() {
    let (_home, session) = editor_home();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    session.history().bookmark("drilled").unwrap();
    assert!(matches!(
        session.history().bookmark("drilled"),
        Err(Error::BranchName { exists: true })
    ));
    set_y(&session, bolt, 2);
    set_y(&session, bolt, 3);
    let marks = session.history().bookmarks().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].name(), "drilled");
    let HistoryStep::At { head, .. } = session.history().goto_bookmark("drilled").unwrap() else {
        panic!("reachable")
    };
    assert_eq!(head, marks[0].commit());
    assert_eq!(head, session.pin().unwrap().commit());
    assert_eq!(head_y(&session, bolt), 1);
    set_y(&session, bolt, 9);
    session.history().goto_bookmark("drilled").unwrap();
    assert_eq!(
        head_y(&session, bolt),
        1,
        "an edit after goto leaves the mark"
    );
    session.history().checkout_history(MAIN).unwrap();
    assert_eq!(head_y(&session, bolt), 3, "going to a mark moves no head");
    session.history().remove_bookmark("drilled").unwrap();
    assert!(session.history().bookmarks().unwrap().is_empty());
    assert!(matches!(
        session.history().goto_bookmark("drilled"),
        Err(Error::UnknownBookmark)
    ));
}

#[test]
fn lines_past_recent_steps_are_deleted_with_their_records_and_answer_a_truncated_boundary() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config().recent_steps(1));
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    let mut first = None;
    for y in 10..20 {
        session.history().undo().unwrap();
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
        session.history().checkout_history(first).unwrap(),
        HistoryStep::TruncatedBoundary
    );
    let stranger = home
        .session(home.governance().register_principal(b"stranger").unwrap())
        .unwrap();
    let probed = stranger.history().checkout_history(first);
    assert!(matches!(probed, Err(Error::Authz(_))), "{probed:?}");
    assert_eq!(head_y(&session, bolt), 19);
}

#[test]
fn a_branch_forbidding_deletion_still_prunes_its_lines_and_removes_its_bookmarks() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config().recent_steps(1));
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&session);
    (home.governance())
        .protect(MAIN, BranchProtection::open().forbid_delete())
        .unwrap();
    set_y(&session, bolt, 1);
    for y in 10..15 {
        session.history().undo().unwrap();
        set_y(&session, bolt, y);
        let live = session.history().lines().unwrap();
        assert!(live.len() <= 1, "retention keeps one line: {live:?}");
    }
    session.history().bookmark("kept").unwrap();
    session.history().remove_bookmark("kept").unwrap();
    assert!(session.history().bookmarks().unwrap().is_empty());
    let main = session.branches().protection(MAIN).unwrap();
    assert!(main.forbids_delete(), "the branch itself stays protected");
}

#[test]
fn lines_bookmarks_and_redo_choices_list_only_what_the_principal_may_read() {
    let (home, editor) = editor_home();
    let bolt = bolt(&editor);
    set_y(&editor, bolt, 1);
    editor.history().bookmark("drilled").unwrap();
    set_y(&editor, bolt, 2);
    editor.history().undo().unwrap();
    assert!(!editor.history().lines().unwrap().is_empty());
    assert!(!editor.history().redo_choices().unwrap().is_empty());
    let stranger = home
        .session(home.governance().register_principal(b"stranger").unwrap())
        .unwrap();
    assert!(stranger.history().lines().unwrap().is_empty());
    assert!(stranger.history().bookmarks().unwrap().is_empty());
    assert!(stranger.history().redo_choices().unwrap().is_empty());
}

#[test]
fn a_reader_without_write_cannot_move_history_or_bookmark() {
    let (home, editor) = editor_home();
    let bolt = bolt(&editor);
    set_y(&editor, bolt, 1);
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    for refused in [
        viewer.history().undo().map(|_| ()),
        viewer.history().bookmark("mine"),
        viewer.begin_gesture().map(|_| ()),
    ] {
        assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    }
    assert_eq!(head_y(&editor, bolt), 1);
}

#[test]
fn a_branch_forbidding_direct_writes_refuses_undo_and_gestures() {
    let (home, editor) = editor_home();
    let bolt = bolt(&editor);
    set_y(&editor, bolt, 1);
    home.governance()
        .protect(MAIN, BranchProtection::open().forbid_direct_writes())
        .unwrap();
    for refused in [
        editor.history().undo().map(|_| ()),
        editor.begin_gesture().map(|_| ()),
    ] {
        assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    }
    assert_eq!(head_y(&editor, bolt), 1);
}

#[test]
fn a_principal_without_read_on_a_line_neither_checks_it_out_nor_follows_its_bookmark() {
    let (home, editor) = editor_home();
    let bolt = bolt(&editor);
    set_y(&editor, bolt, 1);
    editor.history().bookmark("before").unwrap();
    let stranger = home
        .session(home.governance().register_principal(b"stranger").unwrap())
        .unwrap();
    let refused = stranger.history().checkout_history(MAIN).map(|_| ());
    assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    for hidden in [
        stranger.history().goto_bookmark("before").map(|_| ()),
        stranger.history().remove_bookmark("before"),
    ] {
        let unknown = stranger.history().goto_bookmark("never").map(|_| ());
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
        stranger.branch().unwrap(),
        MAIN,
        "a refusal moves no session"
    );
}

#[test]
fn a_visible_bookmark_cannot_cost_an_editor_their_last_future() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config().recent_steps(1));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let part = bolt(&editor);
    editor.history().bookmark("start").unwrap();
    set_y(&editor, part, 1);
    editor.history().undo().unwrap();
    let future = editor.history().lines().unwrap()[0].line();
    set_y(&editor, part, 2);
    assert_eq!(viewer.history().bookmarks().unwrap().len(), 1);
    assert!(matches!(
        viewer.history().goto_bookmark("start"),
        Err(Error::Authz(_))
    ));
    assert_eq!(viewer.branch().unwrap(), MAIN);
    assert_eq!(editor.history().lines().unwrap()[0].line(), future);
    editor.history().checkout_history(future).unwrap();
    assert_eq!(head_y(&editor, part), 1);
}

#[test]
fn refused_redo_keeps_the_original_standing() {
    use super::fixture::grant;
    use worth_query_host::GrantTarget;
    let (home, editor) = editor_home();
    let who = principal(&home, "limited", VIEWER);
    grant(
        &home,
        ("may commit", who),
        EDITOR,
        GrantTarget::Branch(MAIN),
    );
    let limited = home.session(who).unwrap();
    let part = bolt(&editor);
    let original = editor.branches().create("other").unwrap();
    limited.branches().switch(original).unwrap();
    set_y(&editor, part, 1);
    editor.history().undo().unwrap();
    assert_eq!(
        limited.pin().unwrap().commit(),
        editor.pin().unwrap().commit()
    );
    assert!(matches!(
        limited.history().redo_to(MAIN),
        Err(Error::Authz(_))
    ));
    assert_eq!(limited.branch().unwrap(), original);
    assert_eq!(head_y(&editor, part), 0);
}

#[test]
fn retention_skips_a_line_under_a_gesture_and_prunes_the_next_one() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config().recent_steps(2));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let part = bolt(&editor);
    let history = editor.history();
    set_y(&editor, part, 1);
    history.undo().unwrap();
    let first = history.lines().unwrap()[0].line();
    history.checkout_history(first).unwrap();
    let gesture = editor.begin_gesture().unwrap();
    history.checkout_history(MAIN).unwrap();
    set_y(&editor, part, 2);
    history.undo().unwrap();
    let second = history.lines().unwrap()[1].line();
    set_y(&editor, part, 3);
    let step = history.undo().unwrap();
    assert_eq!(
        step,
        HistoryStep::At {
            line: MAIN,
            head: editor.pin().unwrap().commit()
        }
    );
    assert_eq!(head_y(&editor, part), 0);
    assert_eq!(
        history.checkout_history(second).unwrap(),
        HistoryStep::TruncatedBoundary
    );
    history.checkout_history(first).unwrap();
    assert_eq!(head_y(&editor, part), 1);
    drop(gesture);
}
