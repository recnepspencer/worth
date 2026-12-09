//! The history tree: an edit after undo keeps the undone future on its
//! own line, redo asks for a choice when futures branch, lines switch in
//! O(1), bookmarks return to a (line, commit), and lines past
//! `RecentSteps(n)` answer a truncated boundary.

use worth_query_host::{HistoryStep, ReadAccess};

use super::fixture::{config, editor_home, open_on, part, principal, Part, EDITOR};

fn head_y<P>(session: &worth_query_host::Session<P>, part: worth_query_decl::EntityRef<Part>) -> i64
where
    worth_query_host::Session<P>: ReadAccess<P>,
{
    session.read(part).unwrap().value(Part::Y).unwrap().unwrap()
}

#[test]
fn edit_after_undo_keeps_the_undone_future_and_redo_asks_to_choose() {
    let (_home, session) = editor_home();
    let (bolt, _) = session
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bolt", 0, 0)))
        .unwrap();
    for y in [1, 2] {
        session
            .batch()
            .unwrap()
            .run(|w| w.set(bolt, Part::Y, y))
            .unwrap();
    }
    let original = session.branch().unwrap();
    session.history().undo().unwrap();
    session.history().undo().unwrap();
    assert_eq!(head_y(&session, bolt), 0);
    session
        .batch()
        .unwrap()
        .run(|w| w.set(bolt, Part::Y, 7))
        .unwrap();
    let diverged = session.branch().unwrap();
    assert_ne!(diverged, original, "the edit continued on a new line");
    assert_eq!(head_y(&session, bolt), 7);
    session.history().undo().unwrap();
    let HistoryStep::ChoiceRequired(choices) = session.history().redo().unwrap() else {
        panic!("two futures")
    };
    assert_eq!(choices.len(), 2);
    assert!(choices.contains(&original) && choices.contains(&diverged));
    session.history().redo_to(original).unwrap();
    assert_eq!(head_y(&session, bolt), 1);
    session.history().redo().unwrap();
    assert_eq!(head_y(&session, bolt), 2);
    session.history().checkout_history(diverged).unwrap();
    assert_eq!(
        head_y(&session, bolt),
        0,
        "the diverged line is still undone"
    );
    session.history().redo().unwrap();
    assert_eq!(head_y(&session, bolt), 7);
}

#[test]
fn bookmark_returns_to_its_line_and_commit() {
    let (_home, session) = editor_home();
    let (bolt, _) = session
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bolt", 0, 0)))
        .unwrap();
    session
        .batch()
        .unwrap()
        .run(|w| w.set(bolt, Part::Y, 1))
        .unwrap();
    session.history().bookmark("drilled").unwrap();
    session
        .batch()
        .unwrap()
        .run(|w| w.set(bolt, Part::Y, 2))
        .unwrap();
    session
        .batch()
        .unwrap()
        .run(|w| w.set(bolt, Part::Y, 3))
        .unwrap();
    let HistoryStep::At { head, .. } = session.history().goto_bookmark("drilled").unwrap() else {
        panic!("reachable")
    };
    assert_eq!(head, session.pin().unwrap().commit());
    assert_eq!(head_y(&session, bolt), 1);
    assert!(matches!(
        session.history().goto_bookmark("missing"),
        Err(worth_query_host::Error::UnknownBookmark)
    ));
}

#[test]
fn lines_past_recent_steps_answer_a_truncated_boundary() {
    let home = open_on(
        worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
        config().recent_steps(1),
    );
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (bolt, _) = session
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bolt", 0, 0)))
        .unwrap();
    session
        .batch()
        .unwrap()
        .run(|w| w.set(bolt, Part::Y, 1))
        .unwrap();
    let mut lines = Vec::new();
    for y in [10, 20, 30] {
        session.history().undo().unwrap();
        session
            .batch()
            .unwrap()
            .run(|w| w.set(bolt, Part::Y, y))
            .unwrap();
        lines.push(session.branch().unwrap());
    }
    let recorded = session.history().lines().unwrap();
    assert!(
        recorded.iter().any(|line| line.truncated()),
        "older lines were truncated: {recorded:?}"
    );
    let truncated = recorded
        .iter()
        .find(|line| line.truncated())
        .unwrap()
        .line();
    assert_eq!(
        session.history().checkout_history(truncated).unwrap(),
        HistoryStep::TruncatedBoundary
    );
    assert_eq!(head_y(&session, bolt), 30);
}
