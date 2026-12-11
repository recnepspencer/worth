//! A gate may judge the movement itself: who moves the ref, how — a
//! revert told apart from a commit — and how each row it reads stood
//! before. Over the changed-rows scope it reads only the rows the movement
//! changed, never one it left alone, so a concurrent edit of another row
//! leaves its commit to land where a whole-table gate's is run again.

use std::sync::{Arc, Mutex};

use worth_authz::{Ability, GrantTarget};
use worth_id::EntityId;
use worth_relational::{
    BranchPolicyDecl, CommitOutcome, ConflictReason, Error, GateDecl, GateLanding, Home,
    InvariantScope, RefMove, RowBefore, ScopedRow, MAIN,
};
use worth_value::Value;

use super::fixture::{principal, NODE, SCOPE};
use super::governed::{govern, grant, home, item, schema, ALICE, NAME, NO_BAD, POLICY};

/// Every movement the gate decided: how and by whom it moved, and each
/// row it was handed as `(row, name before, name after)`.
type Seen = Arc<Mutex<Vec<(GateLanding, Vec<Decided>)>>>;
type Decided = (EntityId, Option<RowBefore>, Option<Vec<Value>>);

/// A gate over `scope` recording what it reads; it refuses nothing.
fn recording(scope: InvariantScope, seen: &Seen) -> GateDecl {
    let seen = Arc::clone(seen);
    let check = move |landing: &GateLanding, _: InvariantScope, rows: &[ScopedRow]| {
        let decided = (rows.iter())
            .map(|row| (row.entity, row.before.clone(), row.aspects[0].clone()))
            .collect();
        seen.lock().unwrap().push((landing.clone(), decided));
        Ok(())
    };
    GateDecl::new((NO_BAD, NODE), &[NAME], move |_| Ok(scope), check)
}

/// A governed home whose gate records over `scope`, with twenty items
/// and Alice writing them.
fn world(scope: InvariantScope) -> (Home, Seen, Vec<EntityId>) {
    let seen = Seen::default();
    let home = home(schema(
        BranchPolicyDecl::new(POLICY).gate(recording(scope, &seen)),
        None,
    ));
    let writer = [
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ];
    grant(&home, ALICE, &writer, GrantTarget::Branch(MAIN));
    grant(&home, ALICE, &writer, GrantTarget::Scope(SCOPE));
    let items = (home.act(MAIN, |tx| {
        (0..20).map(|i| item(tx, &format!("item {i}"), 1)).collect()
    }))
    .unwrap()
    .0;
    govern(&home, MAIN);
    seen.lock().unwrap().clear();
    (home, seen, items)
}

fn rename(home: &Home, item: EntityId, name: &str) -> Result<(), Error> {
    let mut tx = home.begin(MAIN, Some(principal(ALICE)))?;
    tx.put(item, NAME, vec![Value::text(name)])?;
    home.commit(tx, None).into_result().map(drop)
}

fn text(name: &str) -> Option<Vec<Value>> {
    Some(vec![Value::text(name)])
}

#[test]
fn a_changed_rows_gate_reads_only_what_a_commit_changed_with_how_it_stood() {
    let (home, seen, items) = world(InvariantScope::Changed);
    rename(&home, items[3], "renamed").unwrap();
    let stood = RowBefore::Stood {
        scope: SCOPE,
        aspects: vec![text("item 3")],
    };
    let decided = seen.lock().unwrap().clone();
    assert_eq!(decided.len(), 1, "{decided:?}");
    assert_eq!(decided[0].1, vec![(items[3], Some(stood), text("renamed"))]);
    seen.lock().unwrap().clear();
    let mut tx = home.begin(MAIN, Some(principal(ALICE))).unwrap();
    let fresh = item(&mut tx, "fresh", 1).unwrap();
    home.commit(tx, None).into_result().unwrap();
    let decided = seen.lock().unwrap().clone();
    let created = (fresh, Some(RowBefore::Absent), text("fresh"));
    assert_eq!(decided[0].1, vec![created], "a created row stood nowhere");
}

#[test]
fn a_whole_table_gate_reads_every_row_each_as_it_stood() {
    let (home, seen, items) = world(InvariantScope::Table);
    rename(&home, items[3], "renamed").unwrap();
    let decided = seen.lock().unwrap().clone();
    let rows = &decided[0].1;
    assert_eq!(rows.len(), items.len());
    let unchanged = rows.iter().filter(|r| r.1 == Some(RowBefore::Unchanged));
    assert_eq!(
        unchanged.count(),
        items.len() - 1,
        "only the renamed row moved"
    );
}

/// Alice renames one item while another commit renames another; whether
/// her commit still lands.
fn concurrent_rename_lands(scope: InvariantScope) -> Result<(), ConflictReason> {
    let (home, _, items) = world(scope);
    let mut tx = home.begin(MAIN, Some(principal(ALICE))).unwrap();
    tx.put(items[0], NAME, vec![Value::text("mine")]).unwrap();
    tx.stage(|_| Ok(())).unwrap();
    rename(&home, items[1], "theirs").unwrap();
    match home.commit(tx, None) {
        CommitOutcome::ProvenNoEffect(Error::Conflict(reason)) => Err(reason),
        other => other.into_result().map(drop).map_err(|e| panic!("{e:?}")),
    }
}

#[test]
fn a_changed_rows_gate_never_reads_a_row_another_commit_moves_meanwhile() {
    concurrent_rename_lands(InvariantScope::Changed).unwrap();
    assert_eq!(
        concurrent_rename_lands(InvariantScope::Table),
        Err(ConflictReason::ReadSetChanged),
        "the whole-table twin read the other row"
    );
}

#[test]
fn a_gate_learns_who_moves_the_ref_and_tells_a_revert_from_a_commit_and_an_undo() {
    let (home, seen, items) = world(InvariantScope::Changed);
    let mut tx = home.begin(MAIN, Some(principal(ALICE))).unwrap();
    tx.put(items[0], NAME, vec![Value::text("renamed")])
        .unwrap();
    let commit = home
        .commit(tx, None)
        .into_result()
        .unwrap()
        .commit()
        .unwrap();
    home.revert_commit(MAIN, commit, None, None).unwrap();
    home.undo(MAIN, Some(principal(ALICE))).unwrap();
    let moves: Vec<_> = (seen.lock().unwrap().iter())
        .map(|(landing, _)| (landing.movement, landing.actor))
        .collect();
    let alice = Some(principal(ALICE));
    assert_eq!(
        moves,
        vec![
            (RefMove::Commit, alice),
            (RefMove::Revert, None),
            (RefMove::Rewind, alice)
        ]
    );
}
