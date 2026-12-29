//! Twin worlds for readiness (S8): what a merge would land decides a gate
//! verdict only when the requester reads it there, and how many commits
//! the source took to write what it shows never moves a trigger.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{ApprovalReadiness, Home};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, GateReadiness, Resolutions, Tx, MAIN,
};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{principal, SCOPE};
use super::governed::{
    distinct, fork, govern_merges, grant, home, item, item_in, no_bad_in_scope, schema, ALICE,
    HIDDEN, NAME, NO_BAD, POLICY, PRICE, REVIEW,
};

const FEATURE: BranchId = BranchId::new(1);

/// Alice enters both branches and reads the suite's partition.
fn reader(home: &Home) {
    let enter = [Ability::Enter];
    grant(home, ALICE, &enter, GrantTarget::Branch(MAIN));
    grant(home, ALICE, &[Ability::Read], GrantTarget::Scope(SCOPE));
}

fn rename(tx: &mut Tx, node: EntityId, name: &str) -> Result<(), worth_relational::Error> {
    tx.put(node, NAME, vec![Value::text(name)])
}

fn readiness(home: &Home) -> ApprovalReadiness {
    let resolutions = Resolutions::new();
    let reviewed = home
        .ref_transaction(MAIN, principal(ALICE).into())
        .review_merge(
            FEATURE,
            &resolutions,
            principal(ALICE),
            &Default::default(),
            &unbounded_work(),
        );
    reviewed.unwrap().1
}

#[test]
fn a_partition_gate_over_a_row_the_source_moves_in_denied_is_unknown_alike() {
    let verdict = |name: &str| {
        let policy = BranchPolicyDecl::new(POLICY).gate(no_bad_in_scope());
        let home = home(schema(policy, None));
        reader(&home);
        let (denied, _) = home
            .act(MAIN, |tx| {
                item(tx, "good", 1)?;
                item_in(tx, HIDDEN, "denied", 1)
            })
            .unwrap();
        // Alice reads the partition whole on the head, but never `denied`.
        let id = EntityId::new(TableId::new(93), 700_000, 0);
        let read = Rights::of(&[Ability::Read]);
        let deny = Grant::deny(id, principal(ALICE), read, GrantTarget::Entity(denied));
        home.act(MAIN, |tx| tx.grant(&deny)).unwrap();
        assert_eq!(fork(&home), FEATURE);
        home.act(FEATURE, |tx| {
            tx.delete(denied)?;
            tx.insert(denied, 0, SCOPE)?;
            rename(tx, denied, name)?;
            tx.put(denied, PRICE, vec![Value::Int(1)])
        })
        .unwrap();
        home.act(MAIN, |tx| item(tx, "main", 2).map(drop)).unwrap();
        govern_merges(&home, MAIN);
        readiness(&home).gates
    };
    let unknown = vec![(NO_BAD, GateReadiness::Unknown)];
    assert_eq!(verdict("bad"), unknown);
    assert_eq!(verdict("fine"), unknown);
}

#[test]
fn how_many_commits_the_source_took_never_moves_a_trigger() {
    // Both branches rename the label alike, so the merge lands nothing
    // Alice sees; the source may first have repriced a hidden row.
    let review = |hidden_first: bool| {
        let always = ApprovalDecl::new(REVIEW, ApprovalTouch::Always, distinct(1));
        let home = home(schema(BranchPolicyDecl::new(POLICY).approval(always), None));
        reader(&home);
        let ((shown, hidden), _) = home
            .act(MAIN, |tx| {
                Ok((item(tx, "good", 1)?, item_in(tx, HIDDEN, "secret", 1)?))
            })
            .unwrap();
        assert_eq!(fork(&home), FEATURE);
        if hidden_first {
            home.act(FEATURE, |tx| tx.put(hidden, PRICE, vec![Value::Int(2)]))
                .unwrap();
        }
        home.act(FEATURE, |tx| rename(tx, shown, "same")).unwrap();
        home.act(MAIN, |tx| rename(tx, shown, "same")).unwrap();
        govern_merges(&home, MAIN);
        readiness(&home)
    };
    let alone = review(false);
    assert_eq!(alone.approvals, vec![]);
    assert_eq!(review(true), alone);
}
