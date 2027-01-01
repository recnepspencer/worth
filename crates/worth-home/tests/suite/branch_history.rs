//! Undo and redo by group, merges (automatic, conflicting, resolved,
//! fast-forward), cherry-picks, reverts, re-applied merges, gestures, tags
//! and compare-and-set program transitions.

use worth_authz::{Ability, GrantTarget, RebacPolicy};
use worth_home::{ForkNote, MergeOptions, ReplayActor};
use worth_id::EntityId;
use worth_relational::{
    BranchPolicyDecl, ConflictKind, DurabilityPolicy, Error, Resolutions, Side, MAIN,
};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{home, label, labelled, principal, text, LABEL, SCORE};
use super::governed::{self, ALICE, POLICY};

fn rank(home: &worth_home::Home, branch: worth_id::BranchId, node: EntityId) -> Option<Value> {
    home.begin(branch, None)
        .unwrap()
        .get(node, LABEL)
        .unwrap()
        .map(|fields| fields[1].clone())
}

fn set_rank(home: &worth_home::Home, branch: worth_id::BranchId, node: EntityId, rank: i64) {
    home.act(branch, |tx| {
        tx.put(node, LABEL, vec![text("n"), Value::Int(rank)])
    })
    .unwrap();
}

#[test]
fn undo_rewinds_a_whole_group_and_redo_replays_it() {
    let home = home();
    let node = labelled(&home, "n", 1);
    for rank in [2, 3] {
        let mut tx = home.begin(MAIN, None).unwrap();
        tx.set_undo_group(7);
        tx.put(node, LABEL, vec![text("n"), Value::Int(rank)])
            .unwrap();
        home.commit(tx).into_result().unwrap();
    }
    home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(1)));
    home.branch_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(3)));
    assert!(matches!(
        home.branch_head(MAIN)
            .and_then(|head| home.redo(&head, &head, None)),
        Err(Error::NothingToRedo)
    ));
}

#[test]
fn a_new_commit_after_undo_discards_the_redo_tip() {
    let home = home();
    let node = labelled(&home, "n", 1);
    set_rank(&home, MAIN, node, 2);
    home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    set_rank(&home, MAIN, node, 9);
    assert_eq!(home.branch(MAIN).unwrap().redo_tip(), None);
}

#[test]
fn disjoint_changes_on_two_branches_merge_automatically() {
    let home = home();
    let (a, b) = (labelled(&home, "a", 1), labelled(&home, "b", 1));
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| tx.put(a, LABEL, vec![text("a"), Value::Int(5)]))
        .unwrap();
    home.act(fork, |tx| tx.put(b, LABEL, vec![text("b"), Value::Int(6)]))
        .unwrap();
    let receipt = home
        .merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    assert!(receipt.changed());
    assert_eq!(rank(&home, MAIN, a), Some(Value::Int(5)));
    assert_eq!(rank(&home, MAIN, b), Some(Value::Int(6)));
}

#[test]
fn concurrent_edits_of_one_row_surface_a_conflict_until_resolved() {
    let home = home();
    let node = labelled(&home, "n", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    set_rank(&home, MAIN, node, 2);
    set_rank(&home, fork, node, 3);
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].kind(), ConflictKind::BothModified);
    assert!(matches!(
        home.merge_branch(MAIN, fork, &MergeOptions::default(), None),
        Err(Error::MergeConflicts { conflicts: 1 })
    ));
    let mut resolutions = Resolutions::new();
    resolutions.choose(&preview.conflicts[0], Side::Source);
    let resolved = home
        .preview_merge(MAIN, fork, &resolutions, &unbounded_work())
        .unwrap();
    let options = MergeOptions {
        resolutions,
        expected: Some(resolved.proposal.digest()),
        ..MergeOptions::default()
    };
    home.merge_branch(MAIN, fork, &options, None).unwrap();
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(3)));
}

#[test]
fn a_merge_whose_plan_changed_since_preview_is_refused() {
    let home = home();
    let node = labelled(&home, "n", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    set_rank(&home, fork, node, 3);
    set_rank(&home, MAIN, node, 4);
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    set_rank(&home, fork, node, 5);
    let options = MergeOptions {
        expected: Some(preview.proposal.digest()),
        ..MergeOptions::default()
    };
    assert!(matches!(
        home.merge_branch(MAIN, fork, &options, None),
        Err(Error::MergePlanChanged)
    ));
}

#[test]
fn counter_aspects_merge_by_adding_both_sides() {
    let home = home();
    let node = home
        .act(MAIN, |tx| {
            let node = label(tx, "c", 1);
            tx.put(node, SCORE, vec![Value::Int(10)])?;
            Ok(node)
        })
        .unwrap()
        .0;
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| tx.put(node, SCORE, vec![Value::Int(13)]))
        .unwrap();
    home.act(fork, |tx| tx.put(node, SCORE, vec![Value::Int(15)]))
        .unwrap();
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(node, SCORE).unwrap(),
        Some(vec![Value::Int(18)])
    );
}

#[test]
fn a_branch_behind_its_source_fast_forwards() {
    let home = home();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    labelled_on(&home, fork, "ahead");
    let receipt = home
        .merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(
        home.branch(MAIN).unwrap().head(),
        home.branch(fork).unwrap().head()
    );
    assert_eq!(receipt.commit(), Some(home.branch(fork).unwrap().head()));
}

fn labelled_on(home: &worth_home::Home, branch: worth_id::BranchId, name: &str) -> EntityId {
    home.act(branch, |tx| Ok(label(tx, name, 1))).unwrap().0
}

#[test]
fn cherry_pick_and_revert_replay_one_commit_forward_and_back() {
    let home = home();
    let node = labelled(&home, "n", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    set_rank(&home, fork, node, 8);
    let picked = home.branch(fork).unwrap().head();
    home.cherry_pick(MAIN, picked, ReplayActor::System, None)
        .unwrap();
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(8)));
    let applied = home.branch(MAIN).unwrap().head();
    home.revert_commit(MAIN, applied, ReplayActor::System, None)
        .unwrap();
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(1)));
}

#[test]
fn an_undone_merge_can_be_reapplied_as_a_merge() {
    let home = home();
    let node = labelled(&home, "n", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    set_rank(&home, fork, node, 4);
    labelled_on(&home, MAIN, "diverge");
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    let merge = home.branch(MAIN).unwrap().head();
    home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(1)));
    home.reapply_undone_merge(MAIN, merge, ReplayActor::System, None)
        .unwrap();
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(4)));
}

#[test]
fn an_adopted_gesture_lands_as_one_commit_and_closes() {
    let home = home();
    let node = labelled(&home, "n", 1);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    assert!(matches!(
        home.begin_gesture(MAIN, None),
        Err(Error::GestureActive(_))
    ));
    for rank in [2, 3, 4] {
        set_rank(&home, gesture, node, rank);
    }
    let before = home.branch(MAIN).unwrap().head();
    home.adopt_gesture(gesture, ReplayActor::System, None)
        .unwrap();
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(4)));
    assert!(home.branch(gesture).is_err());
    home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
}

#[test]
fn a_tag_moves_only_from_the_expected_commit() {
    let home = home();
    let tag = EntityId::new(worth_id::TableId::new(50), 1, 0);
    let first = home.branch(MAIN).unwrap().head();
    home.tag_frontier_expected(tag, None, first).unwrap();
    labelled(&home, "next", 1);
    let second = home.branch(MAIN).unwrap().head();
    assert!(matches!(
        home.tag_frontier_expected(tag, None, second),
        Err(Error::TagMoved)
    ));
    home.tag_frontier_expected(tag, Some(first), second)
        .unwrap();
    assert_eq!(home.tag(tag).unwrap(), Some(second));
}

#[test]
fn a_program_transition_refuses_when_the_head_moved() {
    let schema = governed::builder(BranchPolicyDecl::new(POLICY), None, &[])
        .program_transitions(Ability::Approve)
        .policy(RebacPolicy::new())
        .build()
        .unwrap();
    let home = governed::home(schema);
    governed::grant(&home, ALICE, &[Ability::Approve], GrantTarget::Branch(MAIN));
    let outcome = home.with_program_transition(principal(ALICE), MAIN, |tx| {
        governed::item(tx, "program", 1)?;
        home.act(MAIN, |peer| governed::item(peer, "meanwhile", 1))
    });
    assert!(matches!(
        outcome,
        Err(Error::HeadMoved { branch: MAIN, .. })
    ));
}

#[test]
fn a_head_token_cannot_fence_a_different_branch_with_the_same_head() {
    let home = home();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let expected = home.branch_head(MAIN).unwrap();
    let before = home.branch_head(fork).unwrap();
    assert_eq!(before.head(), expected.head());
    let mut tx = home.begin(fork, None).unwrap();
    label(&mut tx, "foreign", 1);
    assert_eq!(
        tx.expect_head(&expected),
        Err(Error::HeadMoved {
            branch: fork,
            heads: Some(Box::new((expected, before)))
        })
    );
    let outcome = home.commit(tx);
    assert!(matches!(
        outcome.into_result(),
        Err(Error::HeadMoved { branch, .. }) if branch == fork
    ));
    assert_eq!(home.branch_head(fork).unwrap(), before);
}

#[test]
fn undo_and_a_conditional_writer_can_spend_one_observation_only_once() {
    let home = home();
    let node = labelled(&home, "n", 1);
    set_rank(&home, MAIN, node, 2);
    let seen = home.branch_head(MAIN).unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.expect_head(&seen).unwrap();
    tx.put(node, LABEL, vec![text("n"), Value::Int(3)]).unwrap();
    let start = std::sync::Barrier::new(2);
    let (undo, commit) = std::thread::scope(|scope| {
        let undo = scope.spawn(|| {
            start.wait();
            home.undo_keeping(&seen, None).map(|(receipt, _)| receipt)
        });
        start.wait();
        let commit = home.commit(tx).into_result();
        (undo.join().unwrap(), commit)
    });
    let (winner, expected) = match (undo, commit) {
        (Ok(moved), Err(Error::HeadMoved { branch: MAIN, .. })) => (moved, 1),
        (Err(Error::HeadMoved { branch: MAIN, .. }), Ok(written)) => (written, 3),
        other => panic!("one winner and one stale writer: {other:?}"),
    };
    assert_eq!(rank(&home, MAIN, node), Some(Value::Int(expected)));
    assert_eq!(winner.head(), Some(home.branch_head(MAIN).unwrap()));
    assert_eq!(
        winner.head().unwrap().movement_generation(),
        seen.movement_generation() + 1
    );
}
