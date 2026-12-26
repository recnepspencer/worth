//! A purpose is the caller's own declaration, so it only narrows what an
//! allow opens: a deny bound to a purpose binds every audience, whether it
//! declares that purpose, another or none. An allow bound to one opens what
//! its audience may see for it, and never a right to change anything.

use worth_authz::{
    may_ever_hold, Ability, AbilityId, Access, Audience, Authorizer, Decision, DenialReason, Grant,
    GrantTarget, Hop, PathRule, PurposeId, RebacPolicy, RelationKind, Rights,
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

const SALARY: AbilityId = AbilityId::named("acme.hr", "salary");

fn wide() -> RebacPolicy {
    RebacPolicy::new().with_abilities(Rights::NONE.with(Ability::Custom(SALARY)))
}

/// What reader 1 holds of every right on the fixture row's scope, acting
/// for `purpose`: observing, then exercising.
fn held(world: &FactWorld, policy: &RebacPolicy, purpose: Option<PurposeId>) -> [Vec<Ability>; 2] {
    let every = Ability::ALL.into_iter().chain([Ability::Custom(SALARY)]);
    let every: Vec<_> = every.collect();
    let access = || {
        Authorizer::new(world, policy)
            .access(Audience::new(principal(1), MAIN, at(0)).with_purpose(purpose))
            .expect("access")
    };
    let opened = |access: Access<'_>| {
        let opens = |ability: &Ability| {
            let decision = access.check(*ability, row(1, 1)).expect("decision");
            decision == Decision::Allowed
        };
        every.iter().copied().filter(opens).collect()
    };
    [opened(access()), opened(access().acting())]
}

#[test]
fn an_allow_bound_to_a_purpose_opens_what_is_seen_for_it_and_no_change() {
    let every = Ability::ALL.into_iter().chain([Ability::Custom(SALARY)]);
    let every: Vec<_> = every.collect();
    let all = Rights::of(&every);
    let scope = GrantTarget::Scope(row(1, 1).scope());
    let mut granted = FactWorld::new();
    granted.push(Grant::allow(grant_id(9), principal(1), all, scope).for_purpose(AUDIT));
    let mut related = FactWorld::new();
    related.relate_through(row(1, 1).entity(), FLAGGED, principal(1));
    let through = PathRule::allow(all).hop(Hop::out(FLAGGED));
    let by_path = wide().path(through.for_purpose(AUDIT));
    let discloses = [
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Reveal,
        Ability::Enter,
    ];
    let changes = [
        Ability::Write,
        Ability::Merge,
        Ability::Approve,
        Ability::Commit,
        Ability::Protect,
        Ability::BreakGlass,
        Ability::Delete,
    ];
    for (name, world, policy) in [
        ("a grant", &granted, wide()),
        ("a path rule", &related, by_path),
    ] {
        let [seen, done] = held(world, &policy, Some(AUDIT));
        for ability in &every {
            let changing = changes.contains(ability);
            assert_eq!(seen.contains(ability), !changing, "{name}: {ability:?}");
            let disclosing = discloses.contains(ability);
            assert_eq!(done.contains(ability), disclosing, "{name}: {ability:?}");
        }
        for other in [None, Some(PurposeId::new(4))] {
            let nothing: [Vec<Ability>; 2] = Default::default();
            assert_eq!(held(world, &policy, other), nothing, "{name} for {other:?}");
        }
    }
}

#[test]
fn an_allow_bound_to_no_purpose_opens_all_it_holds_for_each() {
    let mut world = FactWorld::new();
    let holds = [Ability::Read, Ability::Write, Ability::Custom(SALARY)];
    world.allow(principal(1), &holds, GrantTarget::Scope(row(1, 1).scope()));
    for purpose in [None, Some(AUDIT)] {
        for opened in held(&world, &wide(), purpose) {
            assert_eq!(opened, holds, "{purpose:?}");
        }
    }
}

#[test]
fn what_a_grant_may_ever_open_counts_every_window_and_no_deny_or_bound_write() {
    let scope = |scope| GrantTarget::Scope(row(scope, 1).scope());
    let both = rights(&[Ability::Read, Ability::Write]);
    let grants = [
        Grant::allow(grant_id(1), principal(1), both, scope(1)).expiring_at(at(1)),
        Grant::allow(grant_id(2), principal(1), both, scope(2)).for_purpose(AUDIT),
        Grant::allow(
            grant_id(3),
            principal(1),
            rights(&[Ability::Write]),
            scope(3),
        )
        .for_purpose(AUDIT),
        Grant::deny(grant_id(4), principal(1), both, scope(1)),
    ];
    assert_eq!(
        may_ever_hold(&grants),
        [(scope(1), both), (scope(2), rights(&[Ability::Read]))]
    );
}
