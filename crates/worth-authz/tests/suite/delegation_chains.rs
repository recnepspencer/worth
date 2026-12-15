//! A delegated grant never reaches past its parent chain: it must attenuate
//! every ancestor (rights, window, purpose and ceiling), every ancestor must
//! be a live, delegable allow on the same target, and a widening, broken,
//! cyclic or overlong chain grants nothing.

use worth_authz::{
    Ability, Audience, Authorizer, DelegationFault, Error, Grant, GrantTarget, PurposeId,
    RebacPolicy, Rights, MAX_DELEGATION_DEPTH,
};
use worth_value::Timestamp;

use super::world::{at, grant_id, principal, rights, row, FactWorld, MAIN};

fn scope() -> GrantTarget {
    GrantTarget::Scope(row(1, 1).scope())
}

/// What `who` holds on the fixture row at `micros`.
fn held(world: &FactWorld, who: u64, micros: i64) -> Rights {
    let policy = RebacPolicy::new();
    Authorizer::new(world, &policy)
        .access(Audience::new(principal(who), MAIN, at(micros)))
        .expect("access")
        .rights_on_row(row(1, 1))
        .expect("rights")
}

fn fault(world: &FactWorld, grant: &Grant, instant: Timestamp) -> Option<DelegationFault> {
    let policy = RebacPolicy::new();
    match Authorizer::new(world, &policy).delegated_rights(grant, instant) {
        Err(Error::DelegationBroken { fault, .. }) => Some(fault),
        _ => None,
    }
}

/// `slot` allows `who` the `abilities` on the scope, delegated from `parent`.
fn delegated(slot: u64, who: u64, abilities: &[Ability], parent: u64) -> Grant {
    Grant::allow(grant_id(slot), principal(who), rights(abilities), scope())
        .delegated_from(grant_id(parent))
}

#[test]
fn a_delegation_widening_its_parents_rights_grants_nothing() {
    let mut world = FactWorld::new();
    let rw = [Ability::Read, Ability::Write];
    world.push(Grant::allow(grant_id(1), principal(1), rights(&rw), scope()).delegable());
    let narrowed = world.push(delegated(2, 2, &[Ability::Read], 1).delegable());
    world.push(delegated(3, 3, &[Ability::Read], 2));
    assert_eq!(held(&world, 2, 0), rights(&[Ability::Read]));
    assert_eq!(held(&world, 3, 0), rights(&[Ability::Read]));
    world.revoke(narrowed);
    let widened = world.push(delegated(2, 2, &[Ability::Read, Ability::Approve], 1).delegable());
    assert_eq!(
        held(&world, 2, 0),
        Rights::NONE,
        "approve was never the parent's to give"
    );
    assert_eq!(
        held(&world, 3, 0),
        Rights::NONE,
        "nor does the widening link stand behind a child"
    );
    assert_eq!(
        fault(&world, &widened, at(0)),
        Some(DelegationFault::WidensRights)
    );
}

#[test]
fn a_delegation_stays_inside_its_parents_window_purpose_and_ceiling() {
    let billing = PurposeId::new(7);
    let parent = Grant::allow(grant_id(1), principal(1), rights(&[Ability::Read]), scope())
        .delegable()
        .starting_at(at(10))
        .expiring_at(at(100))
        .for_purpose(billing)
        .with_ceiling(500);
    let inside = delegated(2, 2, &[Ability::Read], 1)
        .starting_at(at(20))
        .expiring_at(at(90))
        .for_purpose(billing)
        .with_ceiling(300);
    let mut world = FactWorld::new();
    world.push(parent);
    world.push(inside);
    let policy = RebacPolicy::new();
    let acting = |purpose| {
        Authorizer::new(&world, &policy)
            .access(Audience::new(principal(2), MAIN, at(50)).with_purpose(purpose))
            .expect("access")
            .rights_on_row(row(1, 1))
            .expect("rights")
    };
    assert_eq!(acting(Some(billing)), rights(&[Ability::Read]));
    assert_eq!(
        acting(None),
        Rights::NONE,
        "a bound grant opens nothing to another purpose"
    );
    let widenings = [
        (inside.starting_at(at(5)), DelegationFault::WidensWindow),
        (
            delegated(2, 2, &[Ability::Read], 1)
                .starting_at(at(20))
                .for_purpose(billing),
            DelegationFault::WidensWindow,
        ),
        (
            delegated(2, 2, &[Ability::Read], 1)
                .starting_at(at(20))
                .expiring_at(at(90)),
            DelegationFault::WidensPurpose,
        ),
        (inside.with_ceiling(501), DelegationFault::RaisesCeiling),
    ];
    for (child, expected) in widenings {
        assert_eq!(fault(&world, &child, at(50)), Some(expected), "{child:?}");
    }
    assert_eq!(fault(&world, &inside, at(50)), None);
}

#[test]
fn revoking_or_expiring_an_ancestor_withdraws_every_descendant() {
    let mut world = FactWorld::new();
    let root = world.push(
        Grant::allow(grant_id(1), principal(1), rights(&[Ability::Read]), scope())
            .delegable()
            .expiring_at(at(100)),
    );
    world.push(
        delegated(2, 2, &[Ability::Read], 1)
            .delegable()
            .expiring_at(at(100)),
    );
    world.push(delegated(3, 3, &[Ability::Read], 2).expiring_at(at(100)));
    assert_eq!(held(&world, 3, 99), rights(&[Ability::Read]));
    assert_eq!(held(&world, 3, 100), Rights::NONE, "the root expired");
    let leaf = world.grants[2];
    assert_eq!(
        fault(&world, &leaf, at(100)),
        Some(DelegationFault::ParentNotLive)
    );
    world.revoke(root);
    assert_eq!(held(&world, 3, 0), Rights::NONE, "the root was revoked");
    assert_eq!(
        fault(&world, &leaf, at(0)),
        Some(DelegationFault::ParentMissing)
    );
}

#[test]
fn a_parent_that_is_not_delegable_or_targets_elsewhere_stands_behind_nothing() {
    let mut world = FactWorld::new();
    world.push(Grant::allow(
        grant_id(1),
        principal(1),
        rights(&[Ability::Read]),
        scope(),
    ));
    let undelegable = world.push(delegated(2, 2, &[Ability::Read], 1));
    let other_scope = GrantTarget::Scope(row(2, 1).scope());
    world.push(
        Grant::allow(
            grant_id(3),
            principal(1),
            rights(&[Ability::Read]),
            other_scope,
        )
        .delegable(),
    );
    let widened = world.push(delegated(4, 4, &[Ability::Read], 3));
    world.push(
        Grant::deny(grant_id(5), principal(1), rights(&[Ability::Read]), scope()).delegable(),
    );
    let under_deny = world.push(delegated(6, 6, &[Ability::Read], 5));
    assert_eq!(held(&world, 2, 0), Rights::NONE);
    assert_eq!(
        fault(&world, &undelegable, at(0)),
        Some(DelegationFault::ParentNotDelegable)
    );
    assert_eq!(
        fault(&world, &widened, at(0)),
        Some(DelegationFault::ParentMissing)
    );
    assert_eq!(
        fault(&world, &under_deny, at(0)),
        Some(DelegationFault::ParentIsDeny)
    );
}

#[test]
fn cycles_and_chains_deeper_than_the_limit_grant_nothing() {
    let mut world = FactWorld::new();
    world.push(delegated(1, 1, &[Ability::Read], 2).delegable());
    let cyclic = world.push(delegated(2, 2, &[Ability::Read], 1).delegable());
    assert_eq!(fault(&world, &cyclic, at(0)), Some(DelegationFault::Cycle));
    assert_eq!(held(&world, 2, 0), Rights::NONE);

    let mut world = FactWorld::new();
    let depth = MAX_DELEGATION_DEPTH as u64;
    world.push(
        Grant::allow(
            grant_id(100),
            principal(100),
            rights(&[Ability::Read]),
            scope(),
        )
        .delegable(),
    );
    for slot in 101..=100 + depth + 1 {
        world.push(delegated(slot, slot, &[Ability::Read], slot - 1).delegable());
    }
    assert_eq!(
        held(&world, 100 + depth, 0),
        rights(&[Ability::Read]),
        "a chain of the limit holds"
    );
    let overlong = world.grants[(depth + 1) as usize];
    assert_eq!(
        fault(&world, &overlong, at(0)),
        Some(DelegationFault::TooDeep)
    );
    assert_eq!(held(&world, 100 + depth + 1, 0), Rights::NONE);
}

#[test]
fn a_deny_with_a_parent_still_denies_in_full() {
    let mut world = FactWorld::new();
    world.allow(principal(1), &[Ability::Read], scope());
    world.push(
        Grant::deny(grant_id(9), principal(1), rights(&[Ability::Read]), scope())
            .delegated_from(grant_id(404)),
    );
    assert_eq!(held(&world, 1, 0), Rights::NONE);
}

#[test]
fn a_delegation_from_an_emergency_elevation_stays_on_its_branch() {
    let elevated = Grant::allow(grant_id(1), principal(1), rights(&[Ability::Read]), scope())
        .delegable()
        .emergency(MAIN);
    let mut world = FactWorld::new();
    world.push(elevated);
    let escaped = delegated(2, 2, &[Ability::Read], 1);
    let confined = delegated(3, 3, &[Ability::Read], 1).emergency(MAIN);
    world.push(escaped);
    world.push(confined);
    assert_eq!(
        fault(&world, &escaped, at(0)),
        Some(DelegationFault::LeavesElevation),
        "a child holding everywhere would outlive the branch the glass broke on"
    );
    assert_eq!(held(&world, 2, 0), Rights::NONE);
    assert_eq!(fault(&world, &confined, at(0)), None);
    assert_eq!(held(&world, 3, 0), rights(&[Ability::Read]));
}

#[test]
fn a_delegation_lapses_while_its_grantor_is_deactivated() {
    let mut world = FactWorld::new();
    world.push(
        Grant::allow(grant_id(1), principal(1), rights(&[Ability::Read]), scope()).delegable(),
    );
    let lent = world.push(delegated(2, 2, &[Ability::Read], 1));
    assert_eq!(held(&world, 2, 0), rights(&[Ability::Read]));
    world.suspended.insert(principal(1));
    assert_eq!(
        fault(&world, &lent, at(0)),
        Some(DelegationFault::GrantorSuspended),
        "a deactivated principal holds no right, so it lends none"
    );
    assert_eq!(held(&world, 2, 0), Rights::NONE);
    world.suspended.remove(&principal(1));
    assert_eq!(held(&world, 2, 0), rights(&[Ability::Read]));
}
