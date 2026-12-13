//! A cherry-pick or revert rests on every row it inspected, including the
//! rows it left alone because the branch already held their result: a
//! commit changing such a row while the replay seals refuses it.

use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use worth_home::{ForkNote, Home, ReplayActor};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{ConflictReason, DurabilityPolicy, Error, MAIN};
use worth_value::Value;

use super::fixture::{label, racing_home, text, LABEL, NOTE};

fn note(home: &Home, branch: BranchId, node: EntityId, value: &str) {
    home.act(branch, |tx| tx.put(node, NOTE, vec![text(value)]))
        .unwrap();
}

fn note_on_main(home: &Home, node: EntityId) -> Option<Vec<Value>> {
    home.begin(MAIN, None).unwrap().get(node, NOTE).unwrap()
}

/// A home whose next armed commit computing a derived output races a
/// commit setting `left`'s note to "raced" on `MAIN`. `left` (note "0")
/// and `relabelled` exist on `MAIN`.
fn racing_note() -> (Home, EntityId, EntityId, Arc<std::sync::atomic::AtomicBool>) {
    let node: Arc<OnceLock<EntityId>> = Arc::new(OnceLock::new());
    let seen = node.clone();
    let (home, armed) = racing_home(move |home| {
        note(home, MAIN, *seen.get().expect("created"), "raced");
    });
    let (left, relabelled) = home
        .act(MAIN, |tx| {
            let left = label(tx, "left", 1);
            tx.put(left, NOTE, vec![text("0")])?;
            Ok((left, label(tx, "relabelled", 1)))
        })
        .unwrap()
        .0;
    assert!(node.set(left).is_ok());
    (home, left, relabelled, armed)
}

/// One commit on `branch` setting `left`'s note to "1" and relabelling
/// `relabelled`, which recomputes its derived length.
fn both(home: &Home, branch: BranchId, left: EntityId, relabelled: EntityId) -> CommitId {
    home.act(branch, |tx| {
        tx.put(left, NOTE, vec![text("1")])?;
        tx.put(relabelled, LABEL, vec![text("renamed"), Value::Int(2)])
    })
    .unwrap();
    home.branch(branch).unwrap().head()
}

fn refused(outcome: &Result<worth_home::Receipt, Error>) -> bool {
    matches!(
        outcome,
        Err(Error::Conflict(ConflictReason::ReadSetChanged))
    )
}

#[test]
fn a_commit_racing_a_cherry_pick_on_a_row_it_left_alone_refuses_it() {
    let (home, left, relabelled, armed) = racing_note();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let picked = both(&home, fork, left, relabelled);
    note(&home, MAIN, left, "1");
    armed.store(true, Ordering::SeqCst);
    let outcome = home.cherry_pick(MAIN, picked, ReplayActor::System, None);
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert!(refused(&outcome), "{outcome:?}");
    assert_eq!(note_on_main(&home, left), Some(vec![text("raced")]));
    assert!(
        matches!(
            home.cherry_pick(MAIN, picked, ReplayActor::System, None),
            Err(Error::MergeConflicts { conflicts: 1 })
        ),
        "a fresh cherry-pick sees the raced row conflict"
    );
}

#[test]
fn a_commit_racing_a_revert_on_a_row_it_left_alone_refuses_it() {
    let (home, left, relabelled, armed) = racing_note();
    let reverted = both(&home, MAIN, left, relabelled);
    note(&home, MAIN, left, "0");
    armed.store(true, Ordering::SeqCst);
    let outcome = home.revert_commit(MAIN, reverted, ReplayActor::System, None);
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert!(refused(&outcome), "{outcome:?}");
    assert_eq!(note_on_main(&home, left), Some(vec![text("raced")]));
    assert!(
        matches!(
            home.revert_commit(MAIN, reverted, ReplayActor::System, None),
            Err(Error::MergeConflicts { conflicts: 1 })
        ),
        "a fresh revert sees the raced row conflict"
    );
}
