//! Merge and approval must agree on the source change even when the
//! target branch has already removed some or all references.

use super::super::fixture::unbounded_work;
use super::super::fixture::{
    admit, as_actor, clock, open, principal, text, ACTOR, LABEL, NODE, OTHER, SCOPE,
};
use super::super::governed::{
    act_as, distinct, fork, govern_merges, grant, plan, BOB, CAROL, POLICY, REVIEW,
};
use super::{CATALOG, EDIT, LINK_PART};
use worth_authz::{Ability, Error as AuthzError, FieldPolicy, GrantTarget, RebacPolicy, Rights};
use worth_home::{Home, ReplayActor, ReplayAs};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, AspectDecl, BranchPolicyDecl, Error, RelationDecl, Resolutions,
    Schema, SchemaBuilder, MAIN,
};
use worth_store::RamDisk;
use worth_value::{DeleteRule, GraphLaw};

// A relation kind and an application aspect intentionally share a number.
const USES: u32 = LABEL.get();

/// A builder whose policy declares the ability linking a part needs.
fn linking() -> SchemaBuilder {
    Schema::builder().policy(RebacPolicy::new().with_abilities(Rights::NONE.with(LINK_PART)))
}

fn shop(builder: SchemaBuilder, touch: ApprovalTouch) -> Home {
    let rule = ApprovalDecl::new(REVIEW, touch, distinct(1));
    let schema = builder
        .table(NODE)
        .table(OTHER)
        .aspect(AspectDecl::field(LABEL, NODE, FieldPolicy::Open))
        .relation(
            RelationDecl::new(USES, NODE, OTHER)
                .target_ability(LINK_PART)
                .laws(&[
                    GraphLaw::CrossContext,
                    GraphLaw::OnDelete(DeleteRule::Detach),
                ]),
        )
        .branch_policy(BranchPolicyDecl::new(POLICY).approval(rule))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    for actor in [ACTOR, BOB] {
        admit(&home, principal(actor), CATALOG, EDIT);
    }
    grant(
        &home,
        ACTOR,
        &[Ability::Merge, Ability::Read, Ability::ReadSensitive],
        GrantTarget::Branch(MAIN),
    );
    grant(&home, BOB, &[Ability::Approve], GrantTarget::Branch(MAIN));
    admit(&home, principal(CAROL), SCOPE, EDIT);
    admit(
        &home,
        principal(CAROL),
        CATALOG,
        &[Ability::Read, LINK_PART],
    );
    home
}

fn orders(home: &Home, linked: bool) -> (EntityId, Vec<EntityId>) {
    home.act(MAIN, |tx| {
        let part = tx.create(OTHER, 0, CATALOG)?;
        let mut orders = Vec::new();
        for _ in 0..3 {
            let order = tx.create(NODE, 0, SCOPE)?;
            tx.put(order, LABEL, vec![text("pending")])?;
            if linked {
                tx.relate(USES, order, part)?;
            }
            orders.push(order);
        }
        Ok((part, orders))
    })
    .unwrap()
    .0
}

fn delete_part(home: &Home, part: EntityId) -> BranchId {
    let branch = fork(home);
    act_as(home, (branch, ACTOR), |tx| tx.delete(part).map(drop)).unwrap();
    branch
}

fn approval_count(home: &Home, source: BranchId) -> usize {
    let actor = principal(ACTOR);
    home.ref_transaction(MAIN, actor.into())
        .review_merge(
            source,
            &Resolutions::new(),
            actor,
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap()
        .1
        .approvals
        .len()
}

fn concurrent(delete: bool, approve: bool) {
    for linked in [false, true] {
        let home = shop(linking(), ApprovalTouch::Table(OTHER));
        let (part, rows) = orders(&home, linked);
        let source = delete_part(&home, part);
        act_as(&home, (MAIN, CAROL), |tx| {
            for order in &rows {
                if delete {
                    tx.delete(*order)?;
                } else {
                    if linked {
                        tx.unrelate(USES, *order, part)?;
                    }
                    tx.put(*order, LABEL, vec![text("processed")])?;
                }
            }
            Ok(())
        })
        .unwrap();
        if approve {
            govern_merges(&home, MAIN);
            assert_eq!(approval_count(&home, source), 1);
            let refused = home.merge_branch(MAIN, source, &as_actor(), None);
            assert!(
                matches!(
                    refused,
                    Err(Error::Authz(AuthzError::QuorumUnmet { rule: REVIEW, .. }))
                ),
                "{refused:?}"
            );
            let digest = plan(&home, MAIN, source);
            home.record_approval(principal(BOB), &digest).unwrap();
            let actor = principal(ACTOR);
            let (_, readiness) = home
                .ref_transaction(MAIN, actor.into())
                .review_merge(
                    source,
                    &Resolutions::new(),
                    actor,
                    &Default::default(),
                    &unbounded_work(),
                )
                .unwrap();
            assert_eq!(
                readiness.approvals[0].1.verdict,
                worth_relational::GateReadiness::Pass
            );
        }
        home.merge_branch(MAIN, source, &as_actor(), None).unwrap();
        let mut landed = home.begin(MAIN, None).unwrap();
        assert!(landed.scope_of(part).unwrap().is_none());
        for order in rows {
            assert_eq!(landed.scope_of(order).unwrap().is_none(), delete);
            assert!(landed.targets(USES, order).unwrap().is_empty());
        }
    }
}

#[test]
fn merge_after_concurrent_unlink() {
    concurrent(false, false);
}

#[test]
fn merge_after_concurrent_order_delete() {
    concurrent(true, false);
}

#[test]
fn approval_after_concurrent_unlink_or_order_delete() {
    concurrent(false, true);
    concurrent(true, true);
}

fn governed_twins(touch: ApprovalTouch) {
    for linked in [false, true] {
        let home = shop(linking(), touch);
        let (part, _) = orders(&home, linked);
        let source = delete_part(&home, part);
        govern_merges(&home, MAIN);
        assert_eq!(approval_count(&home, source), 0);
        home.merge_branch(MAIN, source, &as_actor(), None).unwrap();
    }
}

#[test]
fn approval_table_ignores_detached_orders() {
    governed_twins(ApprovalTouch::Table(NODE));
}

#[test]
fn approval_scope_ignores_detached_orders() {
    governed_twins(ApprovalTouch::Scope(SCOPE));
}

#[test]
fn approval_aspect_ignores_colliding_detach() {
    governed_twins(ApprovalTouch::Aspect(LABEL));
}

#[test]
fn approval_aspect_ignores_colliding_link_creation() {
    let home = shop(linking(), ApprovalTouch::Aspect(LABEL));
    admit(&home, principal(ACTOR), SCOPE, EDIT);
    admit(
        &home,
        principal(ACTOR),
        CATALOG,
        &[Ability::Read, LINK_PART],
    );
    let (part, rows) = orders(&home, false);
    let source = fork(&home);
    act_as(&home, (source, ACTOR), |tx| tx.relate(USES, rows[0], part)).unwrap();
    govern_merges(&home, MAIN);
    assert_eq!(approval_count(&home, source), 0);
    home.merge_branch(MAIN, source, &as_actor(), None).unwrap();
}

#[test]
fn direct_edits_still_trigger_each_approval() {
    for touch in [
        ApprovalTouch::Table(NODE),
        ApprovalTouch::Scope(SCOPE),
        ApprovalTouch::Aspect(LABEL),
    ] {
        let home = shop(linking(), touch);
        admit(&home, principal(ACTOR), SCOPE, EDIT);
        let (_, rows) = orders(&home, false);
        let source = fork(&home);
        act_as(&home, (source, ACTOR), |tx| {
            tx.put(rows[0], LABEL, vec![text("approved")])
        })
        .unwrap();
        govern_merges(&home, MAIN);
        assert_eq!(approval_count(&home, source), 1);
        let result = home.merge_branch(MAIN, source, &as_actor(), None);
        assert!(
            matches!(
                result,
                Err(Error::Authz(AuthzError::QuorumUnmet { rule: REVIEW, .. }))
            ),
            "{touch:?}: {result:?}"
        );
    }
}

#[test]
fn replay_detach_with_an_unrelated_floor() {
    use super::super::{
        co_disclosure_world::{CELL, CELLS},
        group_summary::{builder, measure, SUM},
    };
    let declared = RebacPolicy::new().with_abilities(Rights::NONE.with(LINK_PART));
    let schema = builder()
        .policy(CELLS.inherited(declared))
        .reduction(measure("bank.cent"))
        .program_transitions(Ability::Approve)
        .invariant(worth_relational::InvariantDecl::nonnegative(
            "bank.floor",
            CELL,
            SUM,
        ));
    let home = shop(schema, ApprovalTouch::Table(NODE));
    let (part, _) = orders(&home, true);
    let source = delete_part(&home, part);
    let commit = home.branch(source).unwrap().head();
    home.cherry_pick(
        MAIN,
        commit,
        ReplayActor::Principal(ReplayAs {
            actor: principal(ACTOR).into(),
            source,
        }),
        None,
    )
    .unwrap();
    assert!(home
        .begin(MAIN, None)
        .unwrap()
        .scope_of(part)
        .unwrap()
        .is_none());
}
