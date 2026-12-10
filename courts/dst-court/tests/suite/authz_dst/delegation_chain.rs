//! Restriction preservation along delegation: a generated chain of grants,
//! each link drawn inside its parent or past it field by field, holds
//! rights exactly when every link keeps every restriction of the one above
//! it (rights, window, purpose, ceiling, emergency branch, target) and
//! every ancestor is a live, delegable allow. A deny is never narrowed.
//!
//! Sensitivity: each link widens each restriction past its parent with
//! probability 1/4, and moves its parent to another branch with
//! probability 1/8, so every refusal kind is drawn several times per step;
//! an authorizer that ignored any one of them would hold rights where
//! [`expected`] refuses.

use dst_court::Rng;
use worth_authz::{
    Authorizer, Error, Grant, GrantEffect, GrantParts, GrantTarget, PurposeId, RebacPolicy, Rights,
};
use worth_id::{EntityId, TableId};
use worth_value::Timestamp;

use super::facts::{at, principal, World};
use super::restriction::{generated, purpose, ELSEWHERE, SOURCE};
use super::rights;

/// A few chains of up to four grants on [`SOURCE`], decided at random
/// instants.
pub fn check(rng: &mut Rng) {
    for _ in 0..4 {
        let chain = chain(rng);
        let mut world = World::default();
        for link in &chain {
            world.grants.insert(link.id(), *link);
        }
        let policy = RebacPolicy::new();
        let authorizer = Authorizer::new(&world, &policy);
        let instant = at(rng.range(0, 140) as i64);
        let leaf = chain[0];
        let held = authorizer.delegated_rights(&leaf, instant);
        let want = expected(&chain, instant);
        match (held, want) {
            (Ok(held), Some(want)) => assert_eq!(held, want, "chain {chain:?} at {instant:?}"),
            (Err(Error::DelegationBroken { grant, .. }), None) => {
                assert_eq!(grant, leaf.id(), "the refusal names the leaf of {chain:?}")
            }
            (held, want) => panic!("chain {chain:?} at {instant:?}: held {held:?}, want {want:?}"),
        }
    }
}

/// A leaf first, then its ancestors: each link above the leaf is the parent
/// the link below it names, drawn inside or past it.
fn chain(rng: &mut Rng) -> Vec<Grant> {
    let id = |n: u64| EntityId::new(TableId::new(95), n, 0);
    let depth = rng.range(1, 4);
    let root = generated(rng, depth, GrantTarget::Branch(SOURCE)).parts();
    let mut links = vec![Grant::from_parts(GrantParts {
        id: id(depth),
        parent_grant: None,
        ..root
    })];
    for n in (0..depth).rev() {
        let parent = links.last().expect("the root is drawn first").parts();
        let mut child = drawn_inside(rng, &parent);
        child.id = id(n);
        child.parent_grant = Some(parent.id);
        links.push(Grant::from_parts(child));
    }
    if rng.chance(1, 8) {
        let moved = rng.index(links.len());
        let parts = links[moved].parts();
        links[moved] = Grant::from_parts(GrantParts {
            target: GrantTarget::Branch(ELSEWHERE),
            ..parts
        });
    }
    links.reverse();
    links
}

/// A child of `parent`: each restriction kept inside the parent's with
/// probability 3/4, and drawn anew (possibly past it) otherwise.
fn drawn_inside(rng: &mut Rng, parent: &GrantParts) -> GrantParts {
    let anew = generated(rng, 0, parent.target).parts();
    let inside = |rng: &mut Rng| rng.chance(3, 4);
    GrantParts {
        subject: principal(0),
        rights: if inside(rng) {
            parent.rights.intersect(rights(rng))
        } else {
            anew.rights
        },
        effect: if inside(rng) {
            GrantEffect::Allow
        } else {
            anew.effect
        },
        valid_from: if inside(rng) {
            parent
                .valid_from
                .map(|from| at(from.unix_micros() + rng.range(0, 10) as i64))
        } else {
            anew.valid_from
        },
        expires_at: if inside(rng) {
            parent
                .expires_at
                .map(|end| at(end.unix_micros() - rng.range(0, 10) as i64))
        } else {
            anew.expires_at
        },
        delegable: if inside(rng) { true } else { anew.delegable },
        purpose: if inside(rng) {
            parent.purpose.or_else(|| purpose(rng))
        } else {
            anew.purpose
        },
        ceiling: if inside(rng) {
            parent
                .ceiling
                .map(|ceiling| ceiling - rng.range(0, 5) as i64)
        } else {
            anew.ceiling
        },
        emergency: if inside(rng) {
            parent.emergency
        } else {
            anew.emergency
        },
        ..anew
    }
}

/// The rights the leaf `chain[0]` holds behind its ancestors at `instant`,
/// or `None` when a link loosens a restriction of the one above it or an
/// ancestor cannot stand behind it.
fn expected(chain: &[Grant], instant: Timestamp) -> Option<Rights> {
    let leaf = chain[0];
    if leaf.effect() == GrantEffect::Deny {
        return Some(leaf.rights());
    }
    let mut rights = leaf.rights();
    for (child, parent) in chain.iter().zip(&chain[1..]) {
        let stands = parent.target() == child.target()
            && parent.effect() == GrantEffect::Allow
            && parent.is_delegable()
            && parent.is_live_at(instant);
        if !stands || !restricted_within(child, parent) {
            return None;
        }
        rights = rights.intersect(parent.rights());
    }
    Some(rights)
}

/// Whether `child` keeps every restriction of `parent`: no right, instant,
/// purpose or ceiling past it, and confined to its emergency branch.
fn restricted_within(child: &Grant, parent: &Grant) -> bool {
    let within = |bound: Option<i64>, own: Option<i64>, inside: fn(i64, i64) -> bool| {
        bound.is_none_or(|bound| own.is_some_and(|own| inside(bound, own)))
    };
    let micros = |instant: Option<Timestamp>| instant.map(Timestamp::unix_micros);
    parent.rights().covers(child.rights())
        && within(
            micros(parent.valid_from()),
            micros(child.valid_from()),
            |p, c| p <= c,
        )
        && within(
            micros(parent.expires_at()),
            micros(child.expires_at()),
            |p, c| c <= p,
        )
        && PurposeId::admits(parent.purpose(), child.purpose())
        && within(parent.ceiling(), child.ceiling(), |p, c| c <= p)
        && parent
            .emergency_branch()
            .is_none_or(|branch| child.emergency_branch() == Some(branch))
}
