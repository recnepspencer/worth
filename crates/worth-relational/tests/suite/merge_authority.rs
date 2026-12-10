//! A merge lands only rows the actor could write on the target itself:
//! merge on the target and enter on the source open the gate, and every
//! row and edge the merged diff touches must be writable at the target.
//! Rights on a branch never stand in for rights on its rows, and a refused
//! merge lands nothing.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_id::{EntityId, ScopeKey, TableId};
use worth_relational::{Error, Home, MAIN};
use worth_value::Value;

use super::fixture::{
    as_actor, home, labelled, on, principal, shared_main_with_fork, text, ACTOR, LABEL, NODE, OWNS,
};

/// A partition the actor holds no row grant on.
const FOREIGN: ScopeKey = ScopeKey::new(2);

fn label_of(home: &Home, node: EntityId) -> Option<Vec<Value>> {
    home.begin(MAIN, None).unwrap().get(node, LABEL).unwrap()
}

fn exists(home: &Home, node: EntityId) -> bool {
    home.begin(MAIN, None).unwrap().exists(node).unwrap()
}

fn foreign_node(home: &Home, name: &str) -> EntityId {
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, FOREIGN)?;
        tx.put(node, LABEL, vec![text(name), Value::Int(1)])?;
        Ok(node)
    })
    .unwrap()
    .0
}

/// Every right on `MAIN` itself, which must not admit any row.
fn all_branch_rights(home: &Home) {
    let rights = Rights::of(&[Ability::Read, Ability::Write]).union(Rights::BRANCH_LIFECYCLE);
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(97), 1, 0),
            principal(ACTOR),
            rights,
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
}

fn refused(outcome: Result<worth_relational::Receipt, Error>) -> bool {
    matches!(outcome, Err(Error::Authz(_)))
}

#[test]
fn a_merge_of_rows_the_actor_may_write_lands_beside_target_edits() {
    let home = home();
    let base = labelled(&home, "base", 1);
    let fork = shared_main_with_fork(&home);
    let ours = on(&home, MAIN, "ours");
    home.act(fork, |tx| {
        tx.put(base, LABEL, vec![text("theirs"), Value::Int(2)])
    })
    .unwrap();
    home.merge_branch(MAIN, fork, &as_actor(), None).unwrap();
    assert_eq!(label_of(&home, base).unwrap()[0], text("theirs"));
    assert!(label_of(&home, ours).is_some());
}

#[test]
fn a_merge_editing_a_row_the_actor_may_not_write_lands_nothing() {
    let home = home();
    let foreign = foreign_node(&home, "foreign");
    let fork = shared_main_with_fork(&home);
    all_branch_rights(&home);
    let inside = on(&home, fork, "inside");
    home.act(fork, |tx| {
        tx.put(foreign, LABEL, vec![text("taken"), Value::Int(9)])
    })
    .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    assert!(refused(home.merge_branch(MAIN, fork, &as_actor(), None)));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert_eq!(label_of(&home, foreign).unwrap()[0], text("foreign"));
    assert!(!exists(&home, inside), "nothing of the merge lands");
}

#[test]
fn a_merge_adding_an_inheriting_edge_between_rows_the_actor_may_not_write_lands_nothing() {
    let home = home();
    let (owner, owned) = (foreign_node(&home, "owner"), foreign_node(&home, "owned"));
    let fork = shared_main_with_fork(&home);
    all_branch_rights(&home);
    let inside = on(&home, fork, "inside");
    // Under the suite policy what `owned` is owned by through `OWNS` passes
    // its grants down, so the edge changes what both ends disclose.
    home.act(fork, |tx| tx.relate(OWNS, owned, owner)).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    assert!(refused(home.merge_branch(MAIN, fork, &as_actor(), None)));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert!(!exists(&home, inside), "nothing of the merge lands");
    let targets = home
        .begin(MAIN, None)
        .unwrap()
        .targets(OWNS, owned)
        .unwrap();
    assert!(targets.is_empty());
}
