//! `Draft::reparent` moves an owned row under another parent in one
//! write: its owner edge, owned key and cascade follow it, and the spine
//! admits the write on the row and both parents. No row can become its own
//! ancestor: `reparent` takes a parent of the owner type, and an ownership
//! cycle among entity types does not compile (`ui/ownership_cycle.rs` in
//! worth-query-decl) nor assemble. A merge preview lands a move made on a
//! branch as the old owner edge removed and the new one added.

use worth_query_decl::{Ability, EntityRef, Rights, ScopeKey};
use worth_query_host::{Acted, Error, Grant, GrantTarget, Run, Session, SnapshotRead};
use worth_query_ops::OpsReadExt;
use worth_value::GraphBreach;

use super::fixture::SCOPE;
use super::fixture::{
    editor_home, grant, principal, Cad, CadOp, CadOps, DeletePart, EditCad, Hole, Part, EDITOR,
    OWNER,
};

/// Another partition the editor edits.
const ELSEWHERE: ScopeKey = ScopeKey::__from_raw_storage(1);

fn plate(session: &Session<Cad>, scope: ScopeKey, name: &str) -> EntityRef<Part> {
    session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: Some((scope).get()),
            name: crate::suite::fixture::text(name),
            x: 0,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn hole(session: &Session<Cad>, on: EntityRef<Part>, slot: u16, depth: i64) -> EntityRef<Hole> {
    session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertHole {
                    scope: None,
                    part: on,
                    slot,
                    depth,
                }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .holes[0]
}

fn reparent(session: &Session<Cad>, id: EntityRef<Hole>, to: EntityRef<Part>) -> Result<(), Error> {
    session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::ReparentHole { hole: id, to }],
            },
        }))
        .and_then(Acted::executed)
        .map(|_| ())
}

fn delete(session: &Session<Cad>, id: EntityRef<Part>) {
    session
        .act(Run::fresh(DeletePart { part: id }))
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
    let before = editor.pin().unwrap();
    reparent(&editor, moved, right).unwrap();
    // The generated owner edge is absent from the program relation catalog.
    assert!(editor
        .pin()
        .unwrap()
        .edge_diff_from(&before)
        .unwrap()
        .is_empty());
    assert_eq!(editor.pin().unwrap().view(moved).unwrap().slot, 1);
    // Slot 1 is free under `left` and taken under `right` now.
    hole(&editor, left, 1, 10);
    let refused = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertHole {
                    scope: None,
                    part: right,
                    slot: 1,
                    depth: 5,
                }],
            },
        }))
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
    assert!(
        matches!(refused, ref __e if __e.category() == worth_query_host::ErrorKind::Invariant),
        "{refused}"
    );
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
    let id = worth_query_host::grant_named(b"fitter-guarded");
    let no_write = Rights::of(&[Ability::Write]);
    let denial = Grant::deny(id, fitter, no_write, GrantTarget::Entity(guarded.id()));
    home.govern(|tx| tx.grant(&denial)).unwrap();
    let fitter = home.session(fitter).unwrap();
    let (outbound, inbound) = (hole(&editor, open, 1, 10), hole(&editor, guarded, 2, 10));
    let into = reparent(&fitter, outbound, guarded).unwrap_err();
    assert!(
        matches!(into, ref e if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "into a parent it may not write: {into}"
    );
    let out = reparent(&fitter, inbound, open).unwrap_err();
    assert!(
        matches!(out, ref e if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "out of a parent it may not write: {out}"
    );
    let in_place = reparent(&fitter, inbound, guarded).unwrap_err();
    assert!(
        matches!(in_place, ref e if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "nor in place, which would tell it the parent: {in_place}"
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
        matches!(worth_query_runtime::error_inner(&refused), worth_query_runtime::ErrorInner::Relational(inner) if matches!(&**inner, worth_relational::Error::Law { law: GraphBreach::CrossContext, .. })),
        "{refused}"
    );
}

#[test]
fn a_merge_preview_lands_a_reparent_as_the_old_owner_edge_removed_and_the_new_one_added() {
    let (home, _) = editor_home();
    let owner = principal(&home, "owner", OWNER);
    let main = home.session(owner).unwrap();
    let (left, right) = (plate(&main, SCOPE, "left"), plate(&main, SCOPE, "right"));
    let moved = hole(&main, left, 1, 10);
    let feature = main.branches().create("move").unwrap();
    grant(
        &home,
        ("owner@move", owner),
        OWNER,
        GrantTarget::Branch(feature),
    );
    let on_feature = home.session(owner).unwrap();
    on_feature.branches().switch(feature).unwrap();
    reparent(&on_feature, moved, right).unwrap();
    let review = (main.branches())
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    assert!(review.conflicts().is_empty());
    let view = review.with_candidate(|p| p.view(moved)).unwrap();
    assert_eq!(view.slot, 1);
    let _ = review.commit(None, None).unwrap();
    // After landing the reparent, slot 1 is free under `left`, taken under `right`,
    // deleting `left` leaves `moved`, and deleting `right` cascades it.
    hole(&main, left, 1, 5);
    assert!(main
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertHole {
                    scope: None,
                    part: right,
                    slot: 1,
                    depth: 5,
                }],
            },
        }))
        .and_then(Acted::executed)
        .is_err());
    delete(&main, left);
    assert!(main.pin().unwrap().exists(moved).unwrap());
    delete(&main, right);
    assert!(!main.pin().unwrap().exists(moved).unwrap());
}

#[test]
fn a_row_whose_parent_is_hidden_answers_as_absent_and_stays_put() {
    let (home, editor) = editor_home();
    let fitter = principal(&home, "fitter", EDITOR);
    let (hidden, open) = (
        plate(&editor, SCOPE, "hidden"),
        plate(&editor, SCOPE, "open"),
    );
    let moved = hole(&editor, hidden, 1, 10);
    let id = worth_query_host::grant_named(b"fitter-hidden");
    let unread = Rights::of(&[Ability::Read]);
    let denial = Grant::deny(id, fitter, unread, GrantTarget::Entity(hidden.id()));
    home.govern(|tx| tx.grant(&denial)).unwrap();
    let fitter = home.session(fitter).unwrap();
    let refused = reparent(&fitter, moved, open).unwrap_err();
    assert!(
        matches!(refused, ref __e if __e.not_found() == Some(moved.id())),
        "the row answers as absent, naming no parent: {refused}"
    );
    // Naming the hidden parent itself finds it absent, as any read would.
    let named = reparent(&fitter, moved, hidden).unwrap_err();
    assert!(
        matches!(named, ref e if e.category() == worth_query_host::ErrorKind::NotFound),
        "{named}"
    );
    // Nothing moved: deleting its parent still takes it.
    delete(&editor, hidden);
    assert!(!editor.pin().unwrap().exists(moved).unwrap());
}
