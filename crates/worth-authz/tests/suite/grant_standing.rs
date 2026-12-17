//! Whether one grant stands, and until when, is one answer: an allow, live,
//! open to the purpose asked for as an audience acting for it is judged,
//! held by the subject named and an active one, granting some right behind
//! a chain that only attenuates, and some right the policy declares. A
//! refusal names why it does not stand.

use worth_authz::{
    Ability, AbilityId, Audience, Authorizer, Decision, DelegationFault, Error, Grant, GrantTarget,
    PurposeId, RebacPolicy, Rights,
};
use worth_value::Timestamp;

use super::world::{at, grant_id, principal, rights, row, FactWorld, MAIN};

fn scope() -> GrantTarget {
    GrantTarget::Scope(row(1, 1).scope())
}

fn read(slot: u64, who: u64) -> Grant {
    Grant::allow(
        grant_id(slot),
        principal(who),
        rights(&[Ability::Read]),
        scope(),
    )
}

fn until(
    world: &FactWorld,
    grant: &Grant,
    subject: Option<u64>,
    (micros, purpose): (i64, Option<PurposeId>),
) -> Result<Option<Timestamp>, Error> {
    until_under(
        &RebacPolicy::new(),
        world,
        grant,
        (subject, micros, purpose),
    )
}

fn until_under(
    policy: &RebacPolicy,
    world: &FactWorld,
    grant: &Grant,
    (subject, micros, purpose): (Option<u64>, i64, Option<PurposeId>),
) -> Result<Option<Timestamp>, Error> {
    let holder = subject.map(principal);
    Authorizer::new(world, policy).grant_stands_until(
        (scope(), grant.id()),
        holder,
        at(micros),
        purpose,
    )
}

#[test]
fn a_standing_grant_stands_until_the_earliest_expiry_of_its_chain() {
    let mut world = FactWorld::new();
    world.push(read(1, 1).delegable().expiring_at(at(100)));
    let mid = world.push(
        read(2, 2)
            .delegable()
            .delegated_from(grant_id(1))
            .expiring_at(at(80)),
    );
    let leaf = world.push(read(3, 3).delegated_from(mid.id()).expiring_at(at(50)));
    let open = world.push(read(4, 4));
    assert_eq!(until(&world, &leaf, Some(3), (0, None)), Ok(Some(at(50))));
    assert_eq!(until(&world, &mid, None, (0, None)), Ok(Some(at(80))));
    assert_eq!(
        until(&world, &open, None, (0, None)),
        Ok(None),
        "never lapses"
    );
    let lapsed = until(&world, &leaf, None, (50, None));
    assert!(matches!(lapsed, Err(Error::GrantWithdrawn { .. })));
}

#[test]
fn a_grant_held_by_another_absent_or_a_deny_does_not_stand() {
    let mut world = FactWorld::new();
    let held = world.push(read(1, 1));
    let withdrawn = Err(Error::GrantWithdrawn {
        grant: held.id(),
        target: scope(),
    });
    assert_eq!(until(&world, &held, Some(2), (0, None)), withdrawn);
    let deny = world.push(Grant::deny(
        grant_id(2),
        principal(1),
        rights(&[Ability::Read]),
        scope(),
    ));
    assert!(matches!(
        until(&world, &deny, None, (0, None)),
        Err(Error::GrantWithdrawn { .. })
    ));
    world.revoke(held);
    assert_eq!(until(&world, &held, None, (0, None)), withdrawn);
}

#[test]
fn a_purpose_bound_grant_stands_for_its_purpose_alone() {
    let (billing, audit) = (PurposeId::new(1), PurposeId::new(2));
    let mut world = FactWorld::new();
    let bound = world.push(read(1, 1).for_purpose(billing));
    let open = world.push(read(2, 1));
    assert!(until(&world, &bound, None, (0, Some(billing))).is_ok());
    for other in [Some(audit), None] {
        assert!(
            until(&world, &bound, None, (0, other)).is_err(),
            "{other:?}"
        );
        assert!(until(&world, &open, None, (0, other)).is_ok(), "{other:?}");
    }
}

#[test]
fn a_suspended_holder_or_grantor_withdraws_the_grant() {
    let mut world = FactWorld::new();
    world.push(read(1, 1).delegable());
    let leaf = world.push(read(2, 2).delegated_from(grant_id(1)));
    world.suspended.insert(principal(2));
    let inactive = Error::PrincipalInactive {
        principal: principal(2),
    };
    assert_eq!(until(&world, &leaf, None, (0, None)), Err(inactive));
    world.suspended.clear();
    world.suspended.insert(principal(1));
    let broken = until(&world, &leaf, None, (0, None));
    assert!(matches!(
        broken,
        Err(Error::DelegationBroken {
            fault: DelegationFault::GrantorSuspended,
            ..
        })
    ));
}

#[test]
fn a_grant_of_only_undeclared_abilities_stands_no_more_than_it_opens_access() {
    let audit = Ability::Custom(AbilityId::named("acme.ledger", "audit"));
    let mut world = FactWorld::new();
    let grant = world.push(
        Grant::allow(grant_id(1), principal(1), Rights::NONE.with(audit), scope()).delegable(),
    );
    let delegated = world.push(
        Grant::allow(grant_id(2), principal(2), Rights::NONE.with(audit), scope())
            .delegated_from(grant_id(1)),
    );
    let undeclared = RebacPolicy::new();
    let declared = RebacPolicy::new().with_abilities(Rights::NONE.with(audit));
    for (policy, stands) in [(&undeclared, false), (&declared, true)] {
        let check = Authorizer::new(&world, policy)
            .access(Audience::new(principal(1), MAIN, at(0)))
            .and_then(|access| access.check(audit, row(1, 1)));
        assert_eq!(check.map(|d| d == Decision::Allowed), Ok(stands));
        for held in [&grant, &delegated] {
            let standing = until_under(policy, &world, held, (None, 0, None));
            match stands {
                true => assert_eq!(standing, Ok(None)),
                false => assert_eq!(
                    standing,
                    Err(Error::GrantWithdrawn {
                        grant: held.id(),
                        target: scope(),
                    })
                ),
            }
        }
    }
}
