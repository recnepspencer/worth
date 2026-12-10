//! A purpose is the caller's own declaration, so it only narrows what an
//! allow opens: a deny bound to a purpose binds every audience, whether it
//! declares that purpose, another or none.

use worth_authz::{
    Ability, Audience, Authorizer, Decision, DenialReason, Grant, GrantTarget, Hop, PathRule,
    PurposeId, RebacPolicy, RelationKind,
};

use super::world::{at, grant_id, principal, rights, row, FactWorld, MAIN};

const AUDIT: PurposeId = PurposeId::new(3);
const FLAGGED: RelationKind = RelationKind::new(60);

/// Reader 1 holds read on the fixture row's scope for any purpose.
fn readable() -> FactWorld {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(row(1, 1).scope()),
    );
    world
}

fn read(world: &FactWorld, policy: &RebacPolicy, purpose: Option<PurposeId>) -> Decision {
    Authorizer::new(world, policy)
        .access(Audience::new(principal(1), MAIN, at(0)).with_purpose(purpose))
        .expect("access")
        .check(Ability::Read, row(1, 1))
        .expect("decision")
}

#[test]
fn a_purpose_bound_deny_grant_binds_every_purpose() {
    let mut world = readable();
    let scope = GrantTarget::Scope(row(1, 1).scope());
    world.push(
        Grant::deny(grant_id(9), principal(1), rights(&[Ability::Read]), scope).for_purpose(AUDIT),
    );
    let policy = RebacPolicy::new();
    for purpose in [Some(AUDIT), Some(PurposeId::new(4)), None] {
        assert_eq!(
            read(&world, &policy, purpose),
            Decision::Denied(DenialReason::ExplicitDeny),
            "declaring {purpose:?} must not step around the deny"
        );
    }
}

#[test]
fn a_purpose_bound_deny_path_rule_binds_every_purpose() {
    let mut world = readable();
    world.relate_through(row(1, 1).entity(), FLAGGED, principal(1));
    let policy = RebacPolicy::new().path(
        PathRule::deny(rights(&[Ability::Read]))
            .hop(Hop::out(FLAGGED))
            .for_purpose(AUDIT),
    );
    for purpose in [Some(AUDIT), Some(PurposeId::new(4)), None] {
        assert_eq!(
            read(&world, &policy, purpose),
            Decision::Denied(DenialReason::ExplicitDeny),
            "declaring {purpose:?} must not step around the deny"
        );
    }
}
