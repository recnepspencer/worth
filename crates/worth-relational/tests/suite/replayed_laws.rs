//! A replay is judged by the laws of the branch it lands on, over what it
//! lands there: a cherry-pick, a revert or a gesture adoption joining two
//! lawful histories into an unlawful graph is refused, and the branch
//! keeps its head. None escalates a manual field (see `manual_resolution`).

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{no_note, DurabilityPolicy, Error, Home, Receipt, MAIN};
use worth_value::GraphBreach;

use super::fixture::{home, label, OWNS};

/// Two nodes on `MAIN`.
fn pair(home: &Home) -> (EntityId, EntityId) {
    home.act(MAIN, |tx| Ok((label(tx, "a", 1), label(tx, "b", 1))))
        .unwrap()
        .0
}

fn fork(home: &Home) -> BranchId {
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap()
}

/// The commit on `branch` relating (or unrelating) `from` to `to`.
fn owns(home: &Home, branch: BranchId, (from, to): (EntityId, EntityId), kept: bool) -> CommitId {
    home.act(branch, |tx| match kept {
        true => tx.relate(OWNS, from, to),
        false => tx.unrelate(OWNS, from, to),
    })
    .unwrap();
    home.branch(branch).unwrap().head()
}

/// Asserts `outcome` is refused as a cycle and `MAIN` still at `head`.
fn refused_as_a_cycle(home: &Home, outcome: Result<Receipt, Error>, head: CommitId) {
    assert!(
        matches!(
            outcome,
            Err(Error::Law {
                law: GraphBreach::Acyclicity,
                ..
            })
        ),
        "{outcome:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn a_cherry_pick_closing_a_cycle_on_its_target_is_refused() {
    let home = home();
    let (a, b) = pair(&home);
    let feature = fork(&home);
    let picked = owns(&home, feature, (a, b), true);
    let head = owns(&home, MAIN, (b, a), true);
    let outcome = home.cherry_pick(MAIN, picked, None, None);
    refused_as_a_cycle(&home, outcome, head);
}

#[test]
fn a_revert_restoring_an_edge_that_closes_a_cycle_is_refused() {
    let home = home();
    let (a, b) = pair(&home);
    owns(&home, MAIN, (a, b), true);
    let unrelated = owns(&home, MAIN, (a, b), false);
    let head = owns(&home, MAIN, (b, a), true);
    let outcome = home.revert_commit(MAIN, unrelated, None, None);
    refused_as_a_cycle(&home, outcome, head);
}

#[test]
fn adopting_a_gesture_that_closes_a_cycle_with_its_branch_is_refused() {
    let home = home();
    let (a, b) = pair(&home);
    let gesture = home.begin_gesture(MAIN).unwrap();
    owns(&home, gesture, (a, b), true);
    let head = owns(&home, MAIN, (b, a), true);
    let outcome = home.adopt_gesture(gesture, None, None);
    refused_as_a_cycle(&home, outcome, head);
}
