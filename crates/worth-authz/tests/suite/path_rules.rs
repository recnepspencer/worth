//! Bounded multi-hop path rules: a three-hop four-eyes rule lets an account's
//! authorized approver approve its payments, a one-hop deny keeps the
//! payment's initiator from approving it whatever else allows it, a
//! three-hop Chinese wall hides a competitor's rows, a purpose-bound rule
//! applies only to that purpose, and an over-budget walk fails closed.

use worth_authz::{
    Ability, Audience, Authorizer, Comparison, Decision, DenialReason, Error, FieldRef,
    GrantTarget, Hop, HopPredicate, PathRule, PurposeId, RebacPolicy, RelationKind,
};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::counting_facts::{CountingFacts, Voucher};
use super::world::{at, principal, rights, row, FactWorld, MAIN};

const PAYMENT_ACCOUNT: RelationKind = RelationKind::new(50);
const AUTHORIZED_ON: RelationKind = RelationKind::new(51);
const AUTHORIZED_USER: RelationKind = RelationKind::new(52);
const INITIATED_BY: RelationKind = RelationKind::new(53);
const ROLE: FieldRef = FieldRef::new(SchemaAspectId::new(1), 0);

fn entity(table: u32, slot: u64) -> EntityId {
    EntityId::new(TableId::new(table), slot, 0)
}

fn role(name: &str) -> HopPredicate {
    HopPredicate::new(ROLE, Comparison::Eq, Value::Text(name.into()))
}

/// Payments are approved by an authorized user of their account holding the
/// approver role, and never by their initiator.
fn four_eyes() -> RebacPolicy {
    let approve = rights(&[Ability::Approve]);
    RebacPolicy::new()
        .path(
            PathRule::allow(approve)
                .hop(Hop::out(PAYMENT_ACCOUNT))
                .hop(Hop::back(AUTHORIZED_ON).when(role("approver")))
                .hop(Hop::out(AUTHORIZED_USER)),
        )
        .path(PathRule::deny(approve).hop(Hop::out(INITIATED_BY)))
}

/// Payment row 1/1 on account 400/1 is initiated by alice (1). Alice and bob
/// (2) are approvers of the account, carol (3) only a viewer, and dave (4)
/// approves another account.
fn bank() -> FactWorld {
    let mut world = FactWorld::new();
    let (payment, account) = (row(1, 1).entity(), entity(400, 1));
    world
        .relate_through(payment, PAYMENT_ACCOUNT, account)
        .relate_through(payment, INITIATED_BY, principal(1));
    let authorizations = [
        (1, account, "approver"),
        (2, account, "approver"),
        (3, account, "viewer"),
        (4, entity(400, 2), "approver"),
    ];
    for (who, on, title) in authorizations {
        let authorization = entity(500, who);
        world
            .relate_through(authorization, AUTHORIZED_ON, on)
            .relate_through(authorization, AUTHORIZED_USER, principal(who))
            .set_field(authorization, ROLE, Value::Text(title.into()));
    }
    world
}

fn approve(world: &FactWorld, policy: &RebacPolicy, who: u64, voucher: Voucher) -> Decision {
    let facts = CountingFacts::new(world, voucher);
    Authorizer::new(&facts, policy)
        .access(Audience::new(principal(who), MAIN, at(0)))
        .expect("access")
        .check(Ability::Approve, row(1, 1))
        .expect("decision")
}

#[test]
fn only_an_authorized_approver_other_than_the_initiator_approves() {
    let (world, policy) = (bank(), four_eyes());
    for voucher in [Voucher::Unknown, Voucher::Honest] {
        assert_eq!(approve(&world, &policy, 2, voucher), Decision::Allowed);
        assert_eq!(
            approve(&world, &policy, 1, voucher),
            Decision::Denied(DenialReason::ExplicitDeny),
            "the initiator is denied though the allow path reaches her too"
        );
        for outsider in [3, 4] {
            assert_eq!(
                approve(&world, &policy, outsider, voucher),
                Decision::Denied(DenialReason::NotGranted),
                "{outsider}"
            );
        }
    }
}

#[test]
fn a_path_deny_dominates_a_direct_grant() {
    let mut world = bank();
    world.allow(
        principal(1),
        &[Ability::Approve],
        GrantTarget::Scope(row(1, 1).scope()),
    );
    world.allow(
        principal(1),
        &[Ability::Approve],
        GrantTarget::Entity(row(1, 1).entity()),
    );
    for voucher in [Voucher::Unknown, Voucher::Claim(false)] {
        assert_eq!(
            approve(&world, &four_eyes(), 1, voucher),
            Decision::Denied(DenialReason::ExplicitDeny),
            "{voucher:?}"
        );
    }
}

#[test]
fn a_chinese_wall_hides_a_competitors_rows_from_its_rivals_advisers() {
    const OF_COMPANY: RelationKind = RelationKind::new(60);
    const COMPETES_WITH: RelationKind = RelationKind::new(61);
    const ADVISES: RelationKind = RelationKind::new(62);
    let wall = RebacPolicy::new().path(
        PathRule::deny(rights(&[Ability::Read]))
            .hop(Hop::out(OF_COMPANY))
            .hop(Hop::out(COMPETES_WITH))
            .hop(Hop::back(ADVISES)),
    );
    let (acme, rival) = (entity(600, 1), entity(600, 2));
    let mut world = FactWorld::new();
    world
        .relate_through(row(1, 1).entity(), OF_COMPANY, acme)
        .relate_through(acme, COMPETES_WITH, rival)
        .relate_through(principal(1), ADVISES, rival)
        .relate_through(principal(2), ADVISES, acme);
    world.allow_scopes(principal(1), &[Ability::Read], &[1]);
    world.allow_scopes(principal(2), &[Ability::Read], &[1]);
    let read = |who| {
        Authorizer::new(&world, &wall)
            .access(Audience::new(principal(who), MAIN, at(0)))
            .expect("access")
            .check(Ability::Read, row(1, 1))
            .expect("decision")
    };
    assert_eq!(read(1), Decision::Denied(DenialReason::ExplicitDeny));
    assert_eq!(read(2), Decision::Allowed, "acme's own adviser reads it");
}

#[test]
fn a_purpose_bound_rule_applies_only_to_that_purpose() {
    let audit = PurposeId::new(3);
    let policy = RebacPolicy::new().path(
        PathRule::allow(rights(&[Ability::Read]))
            .hop(Hop::out(INITIATED_BY))
            .for_purpose(audit),
    );
    let world = bank();
    let read = |purpose| {
        Authorizer::new(&world, &policy)
            .access(Audience::new(principal(1), MAIN, at(0)).with_purpose(purpose))
            .expect("access")
            .check(Ability::Read, row(1, 1))
            .expect("decision")
    };
    assert_eq!(read(Some(audit)), Decision::Allowed);
    assert_eq!(read(None), Decision::Denied(DenialReason::NotGranted));
    assert_eq!(
        read(Some(PurposeId::new(4))),
        Decision::Denied(DenialReason::NotGranted)
    );
}

#[test]
fn a_walk_over_the_traversal_budget_fails_closed() {
    let policy = four_eyes().with_traversal_budget(3);
    let mut world = bank();
    for extra in 10..20 {
        let authorization = entity(500, extra);
        world
            .relate_through(authorization, AUTHORIZED_ON, entity(400, 1))
            .relate_through(authorization, AUTHORIZED_USER, principal(extra))
            .set_field(authorization, ROLE, Value::Text("approver".into()));
    }
    let refused = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(2), MAIN, at(0)))
        .expect("access")
        .check(Ability::Approve, row(1, 1));
    assert_eq!(refused, Err(Error::TraversalBudgetExceeded { budget: 3 }));
}

#[test]
fn a_predicate_on_another_kind_or_an_absent_field_admits_nothing() {
    let mut world = bank();
    world.set_field(entity(500, 2), ROLE, Value::Int(1));
    assert_eq!(
        approve(&world, &four_eyes(), 2, Voucher::Unknown),
        Decision::Denied(DenialReason::NotGranted)
    );
    world.fields.clear();
    assert_eq!(
        approve(&world, &four_eyes(), 2, Voucher::Unknown),
        Decision::Denied(DenialReason::NotGranted)
    );
}

#[test]
fn a_last_hop_fanning_in_past_the_budget_fails_closed() {
    let policy = RebacPolicy::new()
        .path(PathRule::allow(rights(&[Ability::Read])).hop(Hop::out(INITIATED_BY)))
        .with_traversal_budget(3);
    let mut world = bank();
    for extra in 10..20 {
        world.relate_through(row(1, 1).entity(), INITIATED_BY, principal(extra));
    }
    let refused = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access")
        .check(Ability::Read, row(1, 1));
    assert_eq!(refused, Err(Error::TraversalBudgetExceeded { budget: 3 }));
}
