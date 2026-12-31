//! Restriction preservation across a fork and an emergency elevation: for
//! generated grants carrying every restriction a grant can (window,
//! purpose, ceiling, delegation link, deny, emergency branch), the fork
//! copy keeps every one of them and lands only on the fork, and an
//! elevation opens nothing on any branch but its own.
//!
//! Sensitivity: every restriction is set on about half the generated
//! grants, and [`preserved`] compares the whole grant, so a copy that drops
//! or loosens any one field fails within a few steps. The negative check in
//! [`check_fork`] shows [`preserved`] refusing a copy that has lost its
//! window, purpose and ceiling.

use dst_court::Rng;
use worth_authz::{
    Ability, Audience, Authorizer, Grant, GrantEffect, GrantParts, GrantTarget, PrincipalStatus,
    PurposeId, RebacPolicy, Rights,
};
use worth_id::{BranchId, EntityId, ScopeKey, TableId};
use worth_relational::ForkGrantCeiling;

use super::facts::{at, entity, principal, row, World, ENTITIES, PRINCIPALS, SCOPES};
use super::rights;

/// The branch every generated branch grant is held on.
pub const SOURCE: BranchId = super::BRANCH;
/// Another branch: a fork of [`SOURCE`], or where an elevation is not.
pub const ELSEWHERE: BranchId = BranchId::new(7);
/// The two purposes generated grants and audiences name.
pub const PURPOSES: [PurposeId; 2] = [PurposeId::new(1), PurposeId::new(2)];

/// Exercise all three ceilings against the same persisted grant rows.
pub fn check_forks(rng: &mut Rng) {
    use std::sync::Arc;
    use worth_home::{ForkNote, ForkPlan, Home, HomeConfig};
    use worth_id::HomeId;
    use worth_relational::{DurabilityPolicy, Schema};
    use worth_store::{RamDisk, RamMedia};
    use worth_value::ManualClock;

    let config = HomeConfig::new(
        HomeId::from_bytes([7; 16]),
        Arc::new(ManualClock::new(at(1))),
    )
    .birth_key(crate::suite::birth_key());
    let schema = Schema::builder().build().expect("the grant schema builds");
    let (home, _) =
        Home::open(RamMedia::new(&RamDisk::new()), schema, config).expect("the grant home opens");
    let grants: Vec<_> = (0..64)
        .map(|n| generated(rng, n, GrantTarget::Branch(SOURCE)))
        .collect();
    home.act(SOURCE, |tx| {
        for grant in &grants {
            tx.grant(grant)?;
        }
        Ok(())
    })
    .expect("the generated grants land");
    let limit = rights(rng);
    for (ceiling, at_most) in [
        (ForkGrantCeiling::inherit_all(), None),
        (ForkGrantCeiling::nothing(), Some(Rights::NONE)),
        (ForkGrantCeiling::at_most(limit), Some(limit)),
    ] {
        let plan = ForkPlan {
            ceiling,
            ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
        };
        let branch = home
            .fork(SOURCE, plan, ForkNote::None)
            .expect("the source forks");
        let target = GrantTarget::Branch(branch);
        let rows = home
            .begin(SOURCE, None)
            .expect("the source opens for reading")
            .list_grants(target)
            .expect("the fork lists its inherited grants");
        for grant in &grants {
            let copy = rows.iter().find(|row| row.id() == grant.id());
            check_fork(grant, copy, target, at_most);
        }
    }
}

pub fn check(rng: &mut Rng) {
    for n in 0..3 {
        check_elevation(rng, n);
    }
}

/// A grant `n` on `target` with every optional restriction set at random.
pub fn generated(rng: &mut Rng, n: u64, target: GrantTarget) -> Grant {
    let window =
        |rng: &mut Rng, low, high| rng.chance(1, 2).then(|| at(rng.range(low, high) as i64));
    Grant::from_parts(GrantParts {
        id: EntityId::new(TableId::new(96), n, 0),
        subject: principal(rng.below(PRINCIPALS)),
        rights: rights(rng),
        target,
        effect: if rng.chance(3, 4) {
            GrantEffect::Allow
        } else {
            GrantEffect::Deny
        },
        valid_from: window(rng, 0, 50),
        expires_at: window(rng, 30, 120),
        parent_grant: rng
            .chance(1, 3)
            .then(|| EntityId::new(TableId::new(96), rng.below(8), 0)),
        delegable: rng.chance(1, 2),
        purpose: purpose(rng),
        ceiling: rng.chance(1, 2).then(|| rng.range(0, 100) as i64),
        emergency: match rng.index(4) {
            0 => Some(SOURCE),
            1 => Some(ELSEWHERE),
            _ => None,
        },
    })
}

/// No purpose, or one of [`PURPOSES`].
pub fn purpose(rng: &mut Rng) -> Option<PurposeId> {
    rng.pick(&[None, Some(PURPOSES[0]), Some(PURPOSES[1])])
        .copied()
        .flatten()
}

/// Whether `copied` holds every restriction of `original` and only the
/// `rights` and `target` it is given: no window, purpose, ceiling,
/// delegation link, effect or elevation loosened.
fn preserved(original: &Grant, copied: &Grant, rights: Rights, target: GrantTarget) -> bool {
    copied.parts()
        == GrantParts {
            rights,
            target,
            ..original.parts()
        }
}

/// A fork copy keeps every restriction, lands only on the fork, copies a
/// deny whole, keeps of an allow only what the ceiling holds, and never
/// carries an elevation off the branch the glass was broken on.
fn check_fork(grant: &Grant, copied: Option<&Grant>, target: GrantTarget, at_most: Option<Rights>) {
    let kept = match (grant.effect(), at_most) {
        (GrantEffect::Deny, _) | (GrantEffect::Allow, None) => grant.rights(),
        (GrantEffect::Allow, Some(at_most)) => grant.rights().intersect(at_most),
    };
    let Some(copied) = copied else {
        assert!(
            grant.emergency_branch().is_some() || kept.is_empty(),
            "a fork dropped {grant:?} under {at_most:?}, though it keeps {kept:?}"
        );
        return;
    };
    assert_eq!(
        grant.emergency_branch(),
        None,
        "an emergency elevation {grant:?} was copied to a fork"
    );
    assert!(
        preserved(grant, copied, kept, target),
        "fork copy {copied:?} of {grant:?} under {at_most:?} lost a restriction or kept {kept:?} wrongly"
    );
    let parts = copied.parts();
    let loosened = Grant::from_parts(GrantParts {
        valid_from: None,
        expires_at: None,
        purpose: None,
        ceiling: None,
        ..parts
    });
    if &loosened != copied {
        assert!(
            !preserved(grant, &loosened, kept, target),
            "the preservation check accepted {loosened:?}, which dropped restrictions of {grant:?}"
        );
    }
}

/// An emergency allow on [`SOURCE`] opens its rights, within its window
/// and purpose, to an audience acting on [`SOURCE`], and nothing to one on
/// any other branch. Bound to a purpose it opens no right to change
/// anything.
fn check_elevation(rng: &mut Rng, n: u64) {
    let e = rng.below(ENTITIES);
    let target = if rng.chance(1, 2) {
        GrantTarget::Entity(entity(e))
    } else {
        GrantTarget::Scope(ScopeKey::__from_raw_storage(e % SCOPES))
    };
    let generated = generated(rng, n, target).parts();
    let elevation = Grant::from_parts(GrantParts {
        effect: GrantEffect::Allow,
        parent_grant: None,
        emergency: Some(SOURCE),
        ..generated
    });
    let mut world = World::default();
    world
        .status
        .insert(elevation.subject(), PrincipalStatus::Active);
    world.grants.insert(elevation.id(), elevation);
    let policy = RebacPolicy::new();
    let authorizer = Authorizer::new(&world, &policy);
    let instant = at(rng.range(0, 140) as i64);
    for acting in [None, Some(PURPOSES[0]), Some(PURPOSES[1])] {
        for branch in [SOURCE, ELSEWHERE] {
            let audience = Audience::new(elevation.subject(), branch, instant).with_purpose(acting);
            let opened = authorizer
                .access(audience)
                .and_then(|access| access.rights_on_row(row(e)))
                .expect("a single-grant world decides");
            let applies = branch == SOURCE
                && elevation.is_live_at(instant)
                && PurposeId::admits(elevation.purpose(), acting);
            let want = match (applies, elevation.purpose()) {
                (false, _) => Rights::NONE,
                (true, None) => elevation.rights(),
                (true, Some(_)) => (elevation.rights().iter())
                    .filter(|ability| !changes(*ability))
                    .fold(Rights::NONE, Rights::with),
            };
            assert_eq!(
                opened, want,
                "elevation {elevation:?} for {acting:?} on {branch:?} at {instant:?}"
            );
        }
    }
}

/// Whether `ability` changes a row, a branch head or a protection.
fn changes(ability: Ability) -> bool {
    match ability {
        Ability::Write
        | Ability::Merge
        | Ability::Approve
        | Ability::Commit
        | Ability::Protect
        | Ability::BreakGlass
        | Ability::Delete => true,
        Ability::Enter
        | Ability::Read
        | Ability::ReadSensitive
        | Ability::Reveal
        | Ability::Fork
        | Ability::Custom(_) => false,
    }
}
