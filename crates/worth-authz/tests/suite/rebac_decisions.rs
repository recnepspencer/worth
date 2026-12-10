//! Relationship-based decisions: groups, inheritance, deny dominance, expiry,
//! inactive principals and the traversal bound.

use worth_authz::{
    Ability, Audience, Authorizer, ClosureIndex, Decision, DenialReason, Error, GrantTarget,
    RebacPolicy,
};

use worth_id::ScopeKey;

use super::world::{at, principal, row, FactWorld, MAIN, PARENT};

fn decide(
    world: &FactWorld,
    policy: &RebacPolicy,
    who: u64,
    ability: Ability,
    scope: u64,
    slot: u64,
) -> Decision {
    let audience = Audience::new(principal(who), MAIN, at(100));
    let access = Authorizer::new(world, policy)
        .access(audience)
        .expect("access");
    access.check(ability, row(scope, slot)).expect("decision")
}

#[test]
fn grants_reach_members_through_nested_groups() {
    let mut world = FactWorld::new();
    let (alice, team, department, company) =
        (principal(1), principal(10), principal(11), principal(12));
    world
        .join(alice, team)
        .join(team, department)
        .join(department, company);
    world.allow(
        company,
        &[Ability::Read],
        GrantTarget::Scope(row(1, 0).scope()),
    );
    let policy = RebacPolicy::new();
    assert_eq!(
        decide(&world, &policy, 1, Ability::Read, 1, 5),
        Decision::Allowed
    );
    assert_eq!(
        decide(&world, &policy, 1, Ability::Write, 1, 5),
        Decision::Denied(DenialReason::NotGranted)
    );
    assert_eq!(
        decide(&world, &policy, 2, Ability::Read, 1, 5),
        Decision::Denied(DenialReason::NotGranted),
        "a principal outside the group chain holds nothing"
    );
}

#[test]
fn grants_on_an_ancestor_reach_rows_only_through_inheriting_relations() {
    let mut world = FactWorld::new();
    let (folder, sub, item) = (row(1, 1).entity(), row(1, 2).entity(), row(1, 3).entity());
    world.relate(item, sub).relate(sub, folder);
    world.allow(principal(1), &[Ability::Read], GrantTarget::Entity(folder));
    let inheriting = RebacPolicy::new().inherit_through(PARENT);
    assert!(decide(&world, &inheriting, 1, Ability::Read, 1, 3).is_allowed());
    assert_eq!(
        decide(&world, &RebacPolicy::new(), 1, Ability::Read, 1, 3),
        Decision::Denied(DenialReason::NotGranted),
        "a relation the policy does not name carries no rights"
    );
}

#[test]
fn a_deny_on_a_group_dominates_an_allow_on_the_member() {
    let mut world = FactWorld::new();
    let (alice, contractors) = (principal(1), principal(20));
    world.join(alice, contractors);
    world.allow(
        alice,
        &[Ability::Read, Ability::Write],
        GrantTarget::Entity(row(1, 1).entity()),
    );
    world.deny(
        contractors,
        &[Ability::Write],
        GrantTarget::Scope(row(1, 1).scope()),
    );
    let policy = RebacPolicy::new();
    assert!(decide(&world, &policy, 1, Ability::Read, 1, 1).is_allowed());
    assert_eq!(
        decide(&world, &policy, 1, Ability::Write, 1, 1),
        Decision::Denied(DenialReason::ExplicitDeny)
    );
}

#[test]
fn a_deny_on_an_inherited_ancestor_dominates_a_direct_allow() {
    let mut world = FactWorld::new();
    let (folder, item) = (row(1, 1).entity(), row(1, 2).entity());
    world.relate(item, folder);
    world.allow(principal(1), &[Ability::Read], GrantTarget::Entity(item));
    world.deny(principal(1), &[Ability::Read], GrantTarget::Entity(folder));
    let policy = RebacPolicy::new().inherit_through(PARENT);
    assert_eq!(
        decide(&world, &policy, 1, Ability::Read, 1, 2),
        Decision::Denied(DenialReason::ExplicitDeny)
    );
}

#[test]
fn grants_expire_exactly_at_their_expiry_instant() {
    let mut world = FactWorld::new();
    let grant = worth_authz::Grant::allow(
        super::world::grant_id(1),
        principal(1),
        super::world::rights(&[Ability::Read]),
        GrantTarget::Scope(ScopeKey::new(1)),
    )
    .expiring_at(at(100));
    world.push(grant);
    let policy = RebacPolicy::new();
    let check = |instant| {
        Authorizer::new(&world, &policy)
            .access(Audience::new(principal(1), MAIN, at(instant)))
            .expect("access")
            .check(Ability::Read, row(1, 1))
            .expect("decision")
    };
    assert!(check(99).is_allowed());
    assert_eq!(check(100), Decision::Denied(DenialReason::NotGranted));
    let deny = worth_authz::Grant::deny(
        super::world::grant_id(2),
        principal(1),
        super::world::rights(&[Ability::Read]),
        GrantTarget::Branch(MAIN),
    )
    .expiring_at(at(50));
    world.push(deny);
    let check = |instant| {
        Authorizer::new(&world, &policy)
            .access(Audience::new(principal(1), MAIN, at(instant)))
            .expect("access")
            .check(Ability::Read, row(1, 1))
            .expect("decision")
    };
    assert_eq!(check(49), Decision::Denied(DenialReason::ExplicitDeny));
    assert!(
        check(50).is_allowed(),
        "an expired deny no longer dominates"
    );
}

#[test]
fn a_suspended_principal_holds_no_rights_whatever_its_grants() {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(ScopeKey::new(1)),
    );
    world.allow(principal(1), &[Ability::Enter], GrantTarget::Branch(MAIN));
    world.suspended.insert(principal(1));
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    assert!(!access.is_active());
    assert_eq!(
        access.check(Ability::Read, row(1, 1)).expect("decision"),
        Decision::Denied(DenialReason::PrincipalInactive)
    );
    assert!(access.rights_on_row(row(1, 1)).expect("rights").is_empty());
    assert!(access.rights_on_branch(MAIN).is_empty());
}

#[test]
fn membership_cycles_terminate_and_still_carry_grants() {
    let mut world = FactWorld::new();
    let groups: Vec<_> = (10..60).map(principal).collect();
    for pair in groups.windows(2) {
        world.join(pair[0], pair[1]);
    }
    world.join(groups[groups.len() - 1], groups[0]);
    world.join(principal(1), groups[25]);
    world.allow(
        groups[3],
        &[Ability::Read],
        GrantTarget::Scope(ScopeKey::new(1)),
    );
    assert!(decide(&world, &RebacPolicy::new(), 1, Ability::Read, 1, 1).is_allowed());
}

#[test]
fn a_traversal_over_budget_fails_closed() {
    let mut world = FactWorld::new();
    let chain: Vec<_> = (10..30).map(principal).collect();
    world.join(principal(1), chain[0]);
    for pair in chain.windows(2) {
        world.join(pair[0], pair[1]);
    }
    let policy = RebacPolicy::new().with_traversal_budget(5);
    let refused = Authorizer::new(&world, &policy).access(Audience::new(principal(1), MAIN, at(0)));
    assert_eq!(
        refused.err(),
        Some(Error::TraversalBudgetExceeded { budget: 5 })
    );
    let roomy = RebacPolicy::new().with_traversal_budget(21);
    assert!(Authorizer::new(&world, &roomy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .is_ok());
}

#[test]
fn maintained_closures_decide_exactly_as_traversal_does() {
    let mut world = FactWorld::new();
    let mut seed = super::world::Seed(0x5eed);
    for member in 1..40 {
        for _ in 0..2 {
            world.join(principal(member), principal(20 + seed.below(30)));
        }
    }
    for slot in 1..60 {
        world.relate(row(1, slot).entity(), row(1, seed.below(60)).entity());
    }
    for slot in 0..25 {
        let target = GrantTarget::Entity(row(1, seed.below(60)).entity());
        let ability = [Ability::Read, Ability::Write][seed.below(2) as usize];
        if slot % 5 == 0 {
            world.deny(principal(20 + seed.below(30)), &[ability], target);
        } else {
            world.allow(principal(20 + seed.below(30)), &[ability], target);
        }
    }
    let membership = ClosureIndex::from_edges(world.memberships.iter().copied());
    let inheritance =
        ClosureIndex::from_edges(world.relations.iter().map(|(from, _, to)| (*from, *to)));
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let traversing = Authorizer::new(&world, &policy);
    let indexed = Authorizer::new(&world, &policy).with_closures(&membership, &inheritance);
    let mut allowed = 0;
    for who in 1..40 {
        let audience = Audience::new(principal(who), MAIN, at(0));
        let (by_walk, by_index) = (
            traversing.access(audience).expect("access"),
            indexed.access(audience).expect("access"),
        );
        assert!(by_walk.subjects().eq(by_index.subjects()));
        for slot in 0..60 {
            let walked = by_walk.rights_on_row(row(1, slot)).expect("rights");
            assert_eq!(
                walked,
                by_index.rights_on_row(row(1, slot)).expect("rights")
            );
            allowed += usize::from(!walked.is_empty());
        }
    }
    assert!(allowed > 0, "the generated world grants something");
}
