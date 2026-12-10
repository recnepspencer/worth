//! `Draft::reparent` moves an owned row under another parent in one
//! write: its owner edge, owned key and cascade follow it, and the spine
//! admits the write on the row and both parents. No row can become its own
//! ancestor: `reparent` takes a parent of the owner type, and an ownership
//! cycle among entity types does not compile (`ui/ownership_cycle.rs` in
//! worth-query-decl) nor assemble.

use worth_query_decl::EntityRef;
use worth_query_host::{Ability, Acted, Error, Grant, GrantTarget, Rights, Run, ScopeKey, Session};
use worth_value::GraphBreach;

use super::fixture::{editor_home, part, principal, Cad, Edit, Hole, Part, EDITOR, SCOPE};

/// Another partition the editor edits.
const ELSEWHERE: ScopeKey = ScopeKey::new(1);

fn plate(session: &Session<Cad>, scope: ScopeKey, name: &str) -> EntityRef<Part> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.in_scope(scope).insert(part(name, 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn hole(session: &Session<Cad>, on: EntityRef<Part>, slot: u16, depth: i64) -> EntityRef<Hole> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert_owned(on, Hole { slot, depth })
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn reparent(session: &Session<Cad>, id: EntityRef<Hole>, to: EntityRef<Part>) -> Result<(), Error> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.reparent(id, to)
        })
        .and_then(Acted::executed)
        .map(|_| ())
}

fn delete(session: &Session<Cad>, id: EntityRef<Part>) {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| w.delete(id))
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn a_reparented_row_takes_its_owned_key_and_cascade_to_the_new_parent() {
    let (_home, editor) = editor_home();
    let (left, right) = (
        plate(&editor, SCOPE, "left"),
        plate(&editor, SCOPE, "right"),
    );
    let moved = hole(&editor, left, 1, 30);
    let taken = hole(&editor, right, 2, 30);
    // Slot 2 is taken under `right`, so a hole keyed 2 cannot move there.
    let clash = hole(&editor, left, 2, 10);
    assert!(reparent(&editor, clash, right).is_err());
    reparent(&editor, moved, right).unwrap();
    assert_eq!(editor.pin().unwrap().row(moved).unwrap().slot, 1);
    // Slot 1 is free under `left` and taken under `right` now.
    hole(&editor, left, 1, 10);
    let refused = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert_owned(right, Hole { slot: 1, depth: 5 })
        })
        .and_then(Acted::executed);
    assert!(refused.is_err(), "{:?}", refused.map(|_| ()));
    // Its parent owns it: deleting `left` leaves it, deleting `right` takes it.
    delete(&editor, left);
    assert!(editor.pin().unwrap().exists(moved).unwrap());
    delete(&editor, right);
    let pin = editor.pin().unwrap();
    assert!(!pin.exists(moved).unwrap() && !pin.exists(taken).unwrap());
}

#[test]
fn a_move_breaking_the_new_parents_invariant_refuses_whole() {
    let (_home, editor) = editor_home();
    let (left, right) = (
        plate(&editor, SCOPE, "left"),
        plate(&editor, SCOPE, "right"),
    );
    let deep = hole(&editor, left, 1, 60);
    hole(&editor, right, 2, 60);
    let refused = reparent(&editor, deep, right).unwrap_err();
    assert!(matches!(refused, Error::Invariant { .. }), "{refused}");
    // Nothing moved: `left` still owns it.
    delete(&editor, left);
    assert!(!editor.pin().unwrap().exists(deep).unwrap());
}

#[test]
fn a_writer_refused_either_parent_cannot_move_the_row() {
    let (home, editor) = editor_home();
    let fitter = principal(&home, "fitter", EDITOR);
    let (open, guarded) = (
        plate(&editor, SCOPE, "open"),
        plate(&editor, SCOPE, "guarded"),
    );
    // The fitter reads `guarded` with the partition but may not write it.
    let id = home.governance().grant_id(b"fitter-guarded");
    let no_write = Rights::of(&[Ability::Write]);
    let denial = Grant::deny(id, fitter, no_write, GrantTarget::Entity(guarded.id()));
    home.governance().grant(&denial).unwrap();
    let fitter = home.session(fitter).unwrap();
    let (outbound, inbound) = (hole(&editor, open, 1, 10), hole(&editor, guarded, 2, 10));
    let into = reparent(&fitter, outbound, guarded).unwrap_err();
    assert!(
        matches!(into, Error::Authz(_)),
        "into a parent it may not write: {into}"
    );
    let out = reparent(&fitter, inbound, open).unwrap_err();
    assert!(
        matches!(out, Error::Authz(_)),
        "out of a parent it may not write: {out}"
    );
    // The editor, who writes both, moves it.
    reparent(&editor, outbound, guarded).unwrap();
    delete(&editor, guarded);
    assert!(!editor.pin().unwrap().exists(outbound).unwrap());
}

#[test]
fn an_owned_row_stays_in_its_parents_partition() {
    let (_home, editor) = editor_home();
    let (here, elsewhere) = (
        plate(&editor, SCOPE, "here"),
        plate(&editor, ELSEWHERE, "elsewhere"),
    );
    let moved = hole(&editor, here, 1, 10);
    let refused = reparent(&editor, moved, elsewhere).unwrap_err();
    assert!(
        matches!(&refused, Error::Relational(inner) if matches!(&**inner, worth_relational::Error::Law { law: GraphBreach::CrossContext, .. })),
        "{refused}"
    );
}
