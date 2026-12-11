//! The writer fence admits a prepared commit without re-running it when
//! nothing it read changed, and refuses with a typed conflict otherwise.

use worth_authz::{Ability, GrantTarget};
use worth_id::SchemaAspectId;
use worth_relational::{no_note, CommitOutcome, ConflictReason, DurabilityPolicy, Error, MAIN};
use worth_value::Value;

use super::fixture::{
    admit, home, label, labelled, lifecycle, principal, text, LABEL, LENGTH, SCOPE,
};

fn conflict(outcome: CommitOutcome) -> ConflictReason {
    match outcome {
        CommitOutcome::ProvenNoEffect(Error::Conflict(reason)) => reason,
        other => panic!("expected a proven conflict, got {other:?}"),
    }
}

#[test]
fn disjoint_commits_prepared_on_one_head_both_publish() {
    let home = home();
    let mut first = home.begin(MAIN, None).unwrap();
    let mut second = home.begin(MAIN, None).unwrap();
    let a = label(&mut first, "a", 1);
    let b = label(&mut second, "b", 2);
    assert!(home.commit(first, None).is_committed());
    assert!(home.commit(second, None).is_committed());
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(tx.exists(a).unwrap() && tx.exists(b).unwrap());
}

#[test]
fn a_commit_whose_read_changed_meanwhile_is_refused() {
    let home = home();
    let node = labelled(&home, "base", 1);
    let mut reader = home.begin(MAIN, None).unwrap();
    let seen = reader.get(node, LABEL).unwrap().unwrap();
    label(
        &mut reader,
        "derived",
        if seen[1] == Value::Int(1) { 10 } else { 20 },
    );
    home.act(MAIN, |tx| {
        tx.put(node, LABEL, vec![text("base"), Value::Int(2)])
    })
    .unwrap();
    assert_eq!(
        conflict(home.commit(reader, None)),
        ConflictReason::ReadSetChanged
    );
}

#[test]
fn two_writes_of_one_row_conflict_as_write_write() {
    let home = home();
    let node = labelled(&home, "row", 1);
    let mut first = home.begin(MAIN, None).unwrap();
    let mut second = home.begin(MAIN, None).unwrap();
    first
        .put(node, LABEL, vec![text("row"), Value::Int(5)])
        .unwrap();
    second
        .put(node, LABEL, vec![text("row"), Value::Int(6)])
        .unwrap();
    assert!(home.commit(first, None).is_committed());
    assert_eq!(
        conflict(home.commit(second, None)),
        ConflictReason::WriteWrite
    );
}

#[test]
fn an_undo_between_prepare_and_commit_refuses_as_rewound() {
    let home = home();
    labelled(&home, "one", 1);
    let mut tx = home.begin(MAIN, None).unwrap();
    label(&mut tx, "two", 2);
    home.undo(MAIN, None).unwrap();
    assert_eq!(conflict(home.commit(tx, None)), ConflictReason::Rewound);
}

#[test]
fn commits_on_different_branches_never_conflict() {
    let home = home();
    let node = labelled(&home, "shared", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let mut on_main = home.begin(MAIN, None).unwrap();
    let mut on_fork = home.begin(fork, None).unwrap();
    on_main
        .put(node, LABEL, vec![text("shared"), Value::Int(2)])
        .unwrap();
    on_fork
        .put(node, LABEL, vec![text("shared"), Value::Int(3)])
        .unwrap();
    assert!(home.commit(on_main, None).is_committed());
    assert!(home.commit(on_fork, None).is_committed());
}

#[test]
fn a_revocation_committed_meanwhile_refuses_the_write_it_admitted() {
    let home = home();
    let writer = principal(1);
    let grant = admit(&home, writer, SCOPE, &[Ability::Read, Ability::Write]);
    let mut tx = home.begin(MAIN, Some(writer)).unwrap();
    label(&mut tx, "by writer", 1);
    home.act(MAIN, |tx| {
        tx.revoke(GrantTarget::Scope(SCOPE), grant)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        conflict(home.commit(tx, None)),
        ConflictReason::ReadSetChanged
    );
}

#[test]
fn a_write_without_the_write_ability_is_refused() {
    let home = home();
    let reader = principal(2);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let mut tx = home.begin(MAIN, Some(reader)).unwrap();
    label(&mut tx, "not allowed", 1);
    assert!(matches!(
        home.commit(tx, None),
        CommitOutcome::ProvenNoEffect(Error::Authz(_))
    ));
}

#[test]
fn a_memo_write_never_restores_a_concurrently_revoked_grant() {
    let home = home();
    let reader = principal(3);
    let grant = admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = labelled(&home, "visible", 1);
    home.act(MAIN, |tx| {
        tx.revoke(GrantTarget::Scope(SCOPE), grant)?;
        Ok(())
    })
    .unwrap();
    home.memo_put(node, SchemaAspectId::new(1), Some(vec![Value::Int(42)]))
        .unwrap();
    assert_eq!(
        home.memo(node, SchemaAspectId::new(1)).unwrap(),
        Some(vec![Value::Int(42)])
    );
    assert!(home
        .view(MAIN, reader, None)
        .unwrap()
        .get(node, LABEL)
        .unwrap()
        .is_none());
}

#[test]
fn derived_outputs_settle_in_the_same_revision_as_their_inputs() {
    let home = home();
    let node = labelled(&home, "seven!!", 1);
    let receipt_head = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(tx.get(node, LENGTH).unwrap(), Some(vec![Value::Int(7)]));
    assert_eq!(home.branch(MAIN).unwrap().head(), receipt_head);
}

#[test]
fn an_action_that_writes_nothing_publishes_nothing() {
    let home = home();
    let head = home.branch(MAIN).unwrap().head();
    let receipt = home.act(MAIN, |_| Ok(())).unwrap().1;
    assert!(!receipt.changed());
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn identical_histories_derive_identical_commit_ids() {
    let heads: Vec<_> = (0..2)
        .map(|_| {
            let home = home();
            labelled(&home, "x", 1);
            labelled(&home, "y", 2);
            home.branch(MAIN).unwrap().head()
        })
        .collect();
    assert_eq!(heads[0], heads[1]);
}

#[test]
fn a_transaction_judges_visibility_on_the_root_it_began_on() {
    let home = home();
    let writer = principal(7);
    admit(&home, writer, SCOPE, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| lifecycle(tx, writer, MAIN)).unwrap();
    let before = labelled(&home, "before", 1);
    let tx = home.begin(MAIN, Some(writer)).unwrap();
    let after = labelled(&home, "after", 2);
    let view = tx.view().unwrap();
    assert_eq!(view.commit(), tx.base_head());
    assert!(view.exists(before).unwrap());
    assert!(
        !view.exists(after).unwrap(),
        "a commit landing meanwhile is not read"
    );
    let unauthenticated = home.begin(MAIN, None).unwrap();
    assert!(matches!(unauthenticated.view(), Err(Error::Schema(_))));
}

#[test]
fn a_matching_stamp_allows_an_authenticated_write_to_publish() {
    let home = home();
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    let node = labelled(&home, "observed", 1);
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
    let stamp = tx.view().unwrap().stamp(node).unwrap().unwrap();
    tx.expect_stamp(node, Some(stamp));
    tx.put(node, LABEL, vec![text("observed"), Value::Int(2)])
        .unwrap();
    let receipt = home.commit(tx, None).into_result().unwrap();
    assert!(receipt.changed());
    assert_eq!(home.census().unwrap().sessions, 0);
    assert_eq!(home.census().unwrap().pinned_snapshots, 0);
    assert_ne!(
        home.view(MAIN, actor, None).unwrap().stamp(node).unwrap(),
        Some(stamp)
    );
}

#[test]
fn a_stale_stamp_refuses_the_write_with_the_failed_entity() {
    let home = home();
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    let node = labelled(&home, "observed", 1);
    let stamp = home
        .view(MAIN, actor, None)
        .unwrap()
        .stamp(node)
        .unwrap()
        .unwrap();
    home.act(MAIN, |tx| {
        tx.put(node, LABEL, vec![text("observed"), Value::Int(2)])
    })
    .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
    tx.expect_stamp(node, Some(stamp));
    tx.put(node, LABEL, vec![text("observed"), Value::Int(3)])
        .unwrap();
    let outcome = home.commit(tx, None);
    assert!(
        matches!(outcome, CommitOutcome::ProvenNoEffect(Error::ExpectationFailed { entity }) if entity == node),
        "{outcome:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert_eq!(home.census().unwrap().total(), 0);
}
