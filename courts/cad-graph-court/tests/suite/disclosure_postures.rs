//! A view's authority posture is everything that decides what its audience
//! may see: it holds for the same audience under the same rights and moves
//! with anything that changes what it may see — another principal, a grant
//! or revocation, a grant window opening or lapsing, a fork clamping its
//! branch grants to nothing — so an output keyed by it is never reused across such a change,
//! while a data commit leaves it, so outputs stay reusable across one.

use cad_graph_court::{READER, SCOPE, TAG};
use worth_authz::{Ability, Grant, GrantEffect, GrantTarget, Rights};
use worth_home::{ForkNote, ForkPlan, ForkProtection};
use worth_id::{BranchId, CommitId, EntityId, TableId};
use worth_relational::{
    AuthorityPosture, DurabilityPolicy, Error, ForkGrantCeiling, ReadView, MAIN,
};
use worth_value::{Timestamp, Value};

use super::court_home::Court;

const LIMITED: EntityId = EntityId::new(TableId::new(99), 30, 0);
const LAPSING: EntityId = EntityId::new(TableId::new(98), 30, 0);
const BRANCH_READ: EntityId = EntityId::new(TableId::new(98), 31, 0);
const BASELINE: EntityId = EntityId::new(TableId::new(98), 32, 0);
const STARTING: EntityId = EntityId::new(TableId::new(98), 33, 0);

/// Whether `view` sees `face`'s tag.
fn tags(view: &ReadView, face: EntityId) -> Result<Vec<Value>, Error> {
    Ok(view
        .get(face, TAG)?
        .map(|_| vec![Value::Bool(true)])
        .unwrap_or_default())
}

/// What `who` sees of `face` on `branch` (at `at`), and the posture it
/// sees it under.
fn seen(
    court: &Court,
    (branch, who, at): (BranchId, EntityId, Option<CommitId>),
    face: EntityId,
) -> (Vec<Value>, AuthorityPosture) {
    let view = court.home.view(branch, who, at).unwrap();
    (tags(&view, face).unwrap(), view.posture().unwrap())
}

fn read() -> Rights {
    Rights::of(&[Ability::Read])
}

#[test]
fn a_posture_holds_only_for_the_same_audience_with_the_same_rights() {
    let court = Court::new();
    let face = court.face(3);
    let reader = seen(&court, (MAIN, READER, None), face);
    assert_eq!(reader, seen(&court, (MAIN, READER, None), face));
    let other = seen(&court, (MAIN, LIMITED, None), face);
    assert_ne!(other.1, reader.1, "another principal discloses otherwise");
    let grant = court.admit(LIMITED, &[Ability::Read]);
    let granted = seen(&court, (MAIN, LIMITED, None), face);
    assert_ne!(granted.1, other.1, "a grant moves it");
    assert_eq!(granted, seen(&court, (MAIN, LIMITED, None), face));
    court.revoke(grant);
    let revoked = seen(&court, (MAIN, LIMITED, None), face);
    assert_ne!(revoked.1, granted.1, "a revocation moves it");
}

#[test]
fn a_posture_moves_once_an_expiring_grant_has_lapsed() {
    let court = Court::new();
    let face = court.face(3);
    let lapse = Timestamp::from_unix_micros(9_000_000);
    court
        .home
        .act(MAIN, |tx| {
            tx.set_principal(LIMITED, true)?;
            let grant = Grant::allow(LAPSING, LIMITED, read(), GrantTarget::Scope(SCOPE));
            tx.grant(&grant.expiring_at(lapse))
        })
        .unwrap();
    let before = seen(&court, (MAIN, LIMITED, None), face);
    assert_eq!(before.0, vec![Value::Bool(true)]);
    assert_eq!(before, seen(&court, (MAIN, LIMITED, None), face));
    court
        .clock
        .advance(std::time::Duration::from_secs(10))
        .unwrap();
    let after = seen(&court, (MAIN, LIMITED, None), face);
    assert_eq!(after.0, Vec::<Value>::new());
    assert_ne!(after.1, before.1);
}

/// What `LIMITED` sees of a face, and its posture, before, again and
/// after a grant of `effect` that starts at a later instant.
fn across_a_starting_grant(
    effect: fn(EntityId, EntityId, Rights, GrantTarget) -> Grant,
) -> [(Vec<Value>, AuthorityPosture); 3] {
    let court = Court::new();
    let face = court.face(3);
    let start = Timestamp::from_unix_micros(9_000_000);
    court
        .home
        .act(MAIN, |tx| {
            tx.set_principal(LIMITED, true)?;
            let starting = effect(STARTING, LIMITED, read(), GrantTarget::Scope(SCOPE));
            if starting.effect() == GrantEffect::Deny {
                tx.grant(&Grant::allow(
                    BASELINE,
                    LIMITED,
                    read(),
                    GrantTarget::Scope(SCOPE),
                ))?;
            }
            tx.grant(&starting.starting_at(start))
        })
        .unwrap();
    let (early, again) = (
        seen(&court, (MAIN, LIMITED, None), face),
        seen(&court, (MAIN, LIMITED, None), face),
    );
    court
        .clock
        .advance(std::time::Duration::from_secs(10))
        .unwrap();
    let late = seen(&court, (MAIN, LIMITED, None), face);
    assert_eq!(early, again, "nothing changed before the start");
    assert_ne!(early.1, late.1, "the start changes what the view discloses");
    [early, again, late]
}

#[test]
fn a_posture_moves_once_a_deny_or_an_allow_grant_has_started() {
    let visible = vec![Value::Bool(true)];
    let denied = across_a_starting_grant(Grant::deny).map(|(tags, _)| tags);
    assert_eq!(denied, [visible.clone(), visible.clone(), Vec::new()]);
    let allowed = across_a_starting_grant(Grant::allow).map(|(tags, _)| tags);
    assert_eq!(allowed, [Vec::new(), Vec::new(), visible]);
}

#[test]
fn a_fork_clamped_to_nothing_moves_the_posture_but_never_the_rows() {
    let court = Court::new();
    let face = court.face(3);
    court.admit(LIMITED, &[Ability::Read]);
    court
        .home
        .act(MAIN, |tx| {
            tx.grant(&Grant::allow(
                BRANCH_READ,
                LIMITED,
                read(),
                GrantTarget::Branch(MAIN),
            ))
        })
        .unwrap();
    let plan = ForkPlan {
        durability: DurabilityPolicy::PowerLossDurable,
        ceiling: ForkGrantCeiling::nothing(),
        protection: ForkProtection::Inherit,
        by: None,
    };
    let clamped = court.home.fork(MAIN, plan, ForkNote::None).unwrap();
    let on_main = seen(&court, (MAIN, LIMITED, None), face);
    let on_fork = seen(&court, (clamped, LIMITED, None), face);
    assert_eq!(on_main.0, vec![Value::Bool(true)]);
    assert_eq!(
        on_fork.0, on_main.0,
        "the rows' rights come from their scope, which no fork clamps"
    );
    assert_ne!(on_main.1, on_fork.1, "the clamped branch grants move it");
}

#[test]
fn a_view_taken_before_a_revocation_differs_from_one_taken_after() {
    let court = Court::new();
    let face = court.face(3);
    let grant = court.admit(LIMITED, &[Ability::Read]);
    let stale = court.home.view(MAIN, LIMITED, None).unwrap();
    court.revoke(grant);
    assert_eq!(tags(&stale, face).unwrap(), vec![Value::Bool(true)]);
    let fresh = seen(&court, (MAIN, LIMITED, None), face);
    assert_eq!(fresh.0, Vec::<Value>::new());
    assert_ne!(stale.posture().unwrap(), fresh.1);
}

#[test]
fn a_data_commit_leaves_the_posture_of_current_and_historical_views() {
    let court = Court::new();
    let face = court.face(3);
    let at = Some(court.home.branch(MAIN).unwrap().head());
    let (before, current) = (
        seen(&court, (MAIN, READER, at), face),
        seen(&court, (MAIN, READER, None), face),
    );
    court.face(4);
    let after = seen(&court, (MAIN, READER, at), face);
    assert_eq!(before, after, "a data commit moves no historical posture");
    assert_eq!(current.1, seen(&court, (MAIN, READER, None), face).1);
}
