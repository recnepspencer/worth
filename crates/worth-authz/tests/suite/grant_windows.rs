//! A grant applies inside its own window, `valid_from <= at < expires_at`,
//! decided against the explicit instant of the request.

use worth_authz::{
    Ability, Audience, Authorizer, Decision, DenialReason, Grant, GrantTarget, RebacPolicy,
};

use super::world::{at, grant_id, principal, rights, row, FactWorld, MAIN};

fn read_at(world: &FactWorld, micros: i64) -> Decision {
    let policy = RebacPolicy::new();
    Authorizer::new(world, &policy)
        .access(Audience::new(principal(1), MAIN, at(micros)))
        .expect("access")
        .check(Ability::Read, row(1, 1))
        .expect("decision")
}

#[test]
fn a_grant_applies_from_valid_from_until_just_before_expires_at() {
    let mut world = FactWorld::new();
    let scope = GrantTarget::Scope(row(1, 1).scope());
    world.push(
        Grant::allow(grant_id(1), principal(1), rights(&[Ability::Read]), scope)
            .starting_at(at(100))
            .expiring_at(at(200)),
    );
    let not_granted = Decision::Denied(DenialReason::NotGranted);
    for (micros, expected) in [
        (99, not_granted),
        (100, Decision::Allowed),
        (199, Decision::Allowed),
        (200, not_granted),
    ] {
        assert_eq!(read_at(&world, micros), expected, "at {micros}");
    }
    let grant = world.grants[0];
    assert_eq!(
        (grant.valid_from(), grant.expires_at()),
        (Some(at(100)), Some(at(200)))
    );
}

#[test]
fn a_deny_dominates_only_inside_its_window() {
    let mut world = FactWorld::new();
    let scope = GrantTarget::Scope(row(1, 1).scope());
    world.allow(principal(1), &[Ability::Read], scope);
    world.push(
        Grant::deny(grant_id(9), principal(1), rights(&[Ability::Read]), scope)
            .starting_at(at(50))
            .expiring_at(at(60)),
    );
    let denied = Decision::Denied(DenialReason::ExplicitDeny);
    assert_eq!(read_at(&world, 49), Decision::Allowed);
    assert_eq!(read_at(&world, 50), denied);
    assert_eq!(read_at(&world, 59), denied);
    assert_eq!(read_at(&world, 60), Decision::Allowed);
}

#[test]
fn a_grant_without_a_window_is_live_at_every_instant() {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(row(1, 1).scope()),
    );
    for micros in [i64::MIN, 0, i64::MAX] {
        assert_eq!(read_at(&world, micros), Decision::Allowed, "at {micros}");
    }
}
