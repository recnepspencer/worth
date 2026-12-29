//! A session may stand on a bookmark's pin and read what was marked, but
//! nothing it does there changes the pin: going to the bookmark always lands
//! on the commit it marked. A session that may not write is told so, never
//! that the branch is a pin.

use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, BranchId, Error, GrantTarget, HistoryStep, Home, Run, Session,
};

use super::fixture::{editor_home, grant, part, principal, Cad, Edit, Part, VIEWER};

fn y(session: &Session<Cad>, part: EntityRef<Part>) -> i64 {
    session.pin().unwrap().view(part).unwrap().y
}

fn set_y(session: &Session<Cad>, part: EntityRef<Part>, y: i64) -> Result<(), Error> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.set(part, Part::Y, y)
        })
        .and_then(Acted::executed)
        .map(drop)
}

/// A part at 1 when `mark` was taken, at 2 since, and the mark's pin.
fn marked() -> (Home<Cad>, Session<Cad>, EntityRef<Part>, BranchId) {
    let (home, session) = editor_home();
    let (bolt, _) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    set_y(&session, bolt, 1).unwrap();
    session.history().bookmark("mark").unwrap();
    let pin = session.history().bookmarks().unwrap()[0].pin();
    set_y(&session, bolt, 2).unwrap();
    (home, session, bolt, pin)
}

#[track_caller]
fn refused_as_pinned(answer: Result<(), Error>, pin: BranchId) {
    match answer {
        Err(Error::Relational(refusal)) => {
            assert_eq!(*refusal, worth_relational::Error::BranchPinned(pin));
        }
        other => panic!("the pin was not refused: {other:?}"),
    }
}

#[test]
fn going_to_a_bookmark_lands_on_its_commit_whatever_was_tried_on_its_pin() {
    let (_home, session, bolt, pin) = marked();
    let history = session.history();
    let commit = history.bookmarks().unwrap()[0].commit();
    for on_pin in [
        |session: &Session<Cad>, pin| session.branches().switch(pin),
        |session: &Session<Cad>, pin| session.history().checkout_history(pin).map(drop),
    ] {
        on_pin(&session, pin).unwrap();
        assert_eq!(y(&session, bolt), 1, "the marked state is readable");
        refused_as_pinned(set_y(&session, bolt, 9), pin);
        refused_as_pinned(
            session
                .history()
                .undo(&session.expected_head().unwrap())
                .map(drop),
            pin,
        );
        refused_as_pinned(session.begin_gesture().map(drop), pin);
        assert_eq!(y(&session, bolt), 1);
    }
    let HistoryStep::Selected { line, head } = history.goto_bookmark("mark").unwrap() else {
        panic!("the bookmark stands");
    };
    assert_eq!(head.head(), commit);
    assert_ne!(line, pin, "work continues on a line of its own");
    set_y(&session, bolt, 9).unwrap();
    history.undo(&session.expected_head().unwrap()).unwrap();
    assert_eq!(y(&session, bolt), 1);
    history.remove_bookmark("mark").unwrap();
    assert!(history.bookmarks().unwrap().is_empty());
    assert!(session.branches().switch(pin).is_err(), "the pin is gone");
}

#[test]
fn a_session_without_write_access_is_not_told_a_branch_is_a_pin() {
    let (home, session, bolt, pin) = marked();
    let plain = session.branches().create("plain").unwrap();
    let viewer = principal(&home, "viewer", VIEWER);
    for branch in [plain, pin] {
        grant(
            &home,
            ("look", viewer),
            &[Ability::Enter],
            GrantTarget::Branch(branch),
        );
    }
    let viewer = home.session(viewer).unwrap();
    let [on_plain, on_pin] = [plain, pin].map(|branch| {
        viewer.branches().switch(branch).unwrap();
        set_y(&viewer, bolt, 9).unwrap_err()
    });
    assert!(matches!(on_plain, Error::Authz(_)), "{on_plain:?}");
    assert_eq!(on_pin.spec(), on_plain.spec());
}
