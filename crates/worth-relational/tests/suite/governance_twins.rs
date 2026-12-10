//! Twin worlds (S8): two homes alike in all a requester reads, differing
//! only in what the source changed in a partition it may not read. Every
//! answer a merge gives that requester — its refusal, its preview, its
//! readiness — is the same in both, so none tells a hidden row apart.

use std::sync::{Arc, OnceLock};

use worth_authz::{Ability, GrantTarget};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, Error, GateDecl, GateReadiness, Home,
    ManualField, MergeLanding, MergeReadiness, Resolutions, Tx, MAIN,
};
use worth_value::Value;

use super::fixture::{principal, SCOPE};
use super::governed::{
    as_principal, distinct, fork, govern, grant, home, item, item_in, no_bad_in_scope, no_bad_row,
    schema, ALICE, HIDDEN, NAME, NO_BAD, POLICY, PRICE, REVIEW,
};

const FEATURE: BranchId = BranchId::new(1);

/// What the source does in the partition the requester may not read.
#[derive(Clone, Copy)]
enum Secret {
    Untouched,
    Repriced(i64),
    /// Renamed on both sides, differently: a row conflict.
    Conflicted,
}

/// Whether `MAIN` moves on after the fork, so the merge is three-way.
#[derive(Clone, Copy, PartialEq)]
enum Main {
    Still,
    Moved,
}

/// The price merges by hand only when the source cuts it.
fn cut() -> ManualField {
    ManualField::new(0).when(|sides| match (sides.base, sides.theirs) {
        (Some(Value::Int(base)), Some(Value::Int(theirs))) => theirs < base,
        _ => false,
    })
}

/// A home under `policy` holding a label Alice reads and a secret one
/// she may not, `FEATURE` renaming the label she reads and treating the
/// secret as `secret` says. Alice merges into `MAIN` and reads the
/// suite's partition, never `HIDDEN`.
fn world(policy: BranchPolicyDecl, secret: Secret, main: Main) -> (Home, EntityId) {
    let home = home(schema(policy, Some(cut())));
    let merger = [Ability::Enter, Ability::Commit, Ability::Merge];
    grant(&home, ALICE, &merger, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ALICE,
        &[Ability::Enter],
        GrantTarget::Branch(FEATURE),
    );
    let rows = [Ability::Read, Ability::Write];
    grant(&home, ALICE, &rows, GrantTarget::Scope(SCOPE));
    let ((shown, hidden), _) = home
        .act(MAIN, |tx| {
            Ok((item(tx, "good", 10)?, item_in(tx, HIDDEN, "secret", 10)?))
        })
        .unwrap();
    assert_eq!(fork(&home), FEATURE);
    home.act(FEATURE, |tx| {
        rename(tx, shown, "fine")?;
        match secret {
            Secret::Untouched => Ok(()),
            Secret::Repriced(price) => tx.put(hidden, PRICE, vec![Value::Int(price)]),
            Secret::Conflicted => rename(tx, hidden, "theirs"),
        }
    })
    .unwrap();
    home.act(MAIN, |tx| {
        if main == Main::Moved {
            item(tx, "main", 1)?;
        }
        match secret {
            Secret::Conflicted => rename(tx, hidden, "ours"),
            _ => Ok(()),
        }
    })
    .unwrap();
    govern(&home, MAIN);
    (home, shown)
}

fn rename(tx: &mut Tx, node: EntityId, name: &str) -> Result<(), Error> {
    tx.put(node, NAME, vec![Value::Text(name.into())])
}

/// What reviewing the merge tells Alice, but the plan digest: it seals
/// the source head, which differs between twins by construction.
fn reviewed(home: &Home) -> (String, Option<String>, MergeReadiness) {
    let resolutions = Resolutions::new();
    let (landing, readiness) = home
        .review_merge((MAIN, FEATURE), &resolutions, principal(ALICE).into())
        .unwrap();
    let MergeLanding { preview, landed } = landing;
    let shown = format!(
        "conflicts {:?} fast-forward {} up-to-date {}",
        preview.conflicts, preview.fast_forward, preview.up_to_date
    );
    (shown, landed.map(|landed| format!("{landed:?}")), readiness)
}

#[test]
fn an_actor_merge_is_refused_alike_whether_a_hidden_manual_field_escalates_or_not() {
    let refusal = |price| {
        let (home, _) = world(
            BranchPolicyDecl::new(POLICY),
            Secret::Repriced(price),
            Main::Moved,
        );
        let result = home.merge_branch(MAIN, FEATURE, &as_principal(ALICE), None);
        assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
        format!("{:?}", result.err())
    };
    // Cutting the hidden price escalates it; raising it does not.
    assert_eq!(refusal(5), refusal(15));
}

#[test]
fn a_preview_is_alike_whether_the_source_touched_a_hidden_manual_field() {
    let policy = || BranchPolicyDecl::new(POLICY);
    let untouched = reviewed(&world(policy(), Secret::Untouched, Main::Still).0);
    let cut = reviewed(&world(policy(), Secret::Repriced(5), Main::Still).0);
    assert_eq!(untouched, cut);
    assert!(untouched.0.contains("fast-forward true"), "{}", untouched.0);
}

#[test]
fn readiness_is_alike_whether_a_hidden_row_conflicts() {
    let policy = || BranchPolicyDecl::new(POLICY).gate(no_bad_in_scope());
    let untouched = reviewed(&world(policy(), Secret::Untouched, Main::Moved).0);
    let conflicted = reviewed(&world(policy(), Secret::Conflicted, Main::Moved).0);
    assert_eq!(untouched, conflicted);
    assert_eq!(untouched.2.gates, vec![(NO_BAD, GateReadiness::Pass)]);
    assert!(untouched.1.is_some(), "the merge lands what Alice reads");
}

#[test]
fn a_rule_only_hidden_changes_trigger_is_reported_alike_as_untriggered() {
    let hidden = ApprovalDecl::new(REVIEW, ApprovalTouch::Scope(HIDDEN), distinct(1));
    let policy = || BranchPolicyDecl::new(POLICY).approval(hidden);
    let untouched = reviewed(&world(policy(), Secret::Untouched, Main::Still).0);
    let raised = reviewed(&world(policy(), Secret::Repriced(15), Main::Still).0);
    assert_eq!(untouched, raised);
    assert_eq!(untouched.2.approvals, vec![]);
    assert!(untouched.0.contains("fast-forward true"), "{}", untouched.0);
}

#[test]
fn a_row_gate_over_a_row_the_source_moves_out_of_sight_is_unknown_alike() {
    let verdict = |name: &str| {
        let watched = Arc::new(OnceLock::new());
        let gate: GateDecl = no_bad_row(watched.clone());
        let policy = BranchPolicyDecl::new(POLICY).gate(gate);
        let (home, shown) = world(policy, Secret::Untouched, Main::Moved);
        watched.set(shown).unwrap();
        home.act(FEATURE, |tx| {
            tx.delete(shown)?;
            tx.insert(shown, 0, HIDDEN)?;
            rename(tx, shown, name)?;
            tx.put(shown, PRICE, vec![Value::Int(10)])
        })
        .unwrap();
        reviewed(&home).2.gates
    };
    let unknown = vec![(NO_BAD, GateReadiness::Unknown)];
    assert_eq!(verdict("bad"), unknown);
    assert_eq!(verdict("fine"), unknown);
}
