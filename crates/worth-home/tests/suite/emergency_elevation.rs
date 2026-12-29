//! Break glass: a principal holding the break-glass ability on a branch
//! elevates itself for a bounded time, giving a reason. The emergency grant
//! and its audit record land in one commit; the audit is delivered as it
//! lands, so no undo or revert passes it; the grant lapses on the home's
//! clock with no commit, and setting the clock back never restores it.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{
    AuditEffect, BreakGlassReason, BreakGlassRequest, ForkNote, Home, HomeConfig, ReplayActor,
};
use worth_id::{BranchId, EntityId, ScopeKey, TableId};
use worth_relational::{
    DurabilityPolicy, EffectIntent, EffectPayload, EffectState, Error, AUDIT_DESTINATION, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, InlineBytes, MonotonicInstant, Timestamp, Value};

use super::fixture::{admit, principal, schema, text, LABEL, NODE, SCOPE};

/// The partition the responder holds no grant on.
const SEALED: ScopeKey = ScopeKey::__from_raw_storage(2);
pub(crate) const RESPONDER: u64 = 70;
pub(crate) const TTL: Duration = Duration::from_secs(60);

/// A wall clock a test sets anywhere, backwards included.
pub(crate) struct SetClock(pub(crate) AtomicI64);

impl SetClock {
    pub(crate) fn shift(&self, micros: i64) {
        self.0.fetch_add(micros, Ordering::SeqCst);
    }
}

impl Clock for SetClock {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_nanos(0)
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        Ok(Timestamp::from_unix_micros(self.0.load(Ordering::SeqCst)))
    }
}

/// A home whose responder may enter `MAIN` and read `SCOPE`, with one
/// labelled node in `SEALED` it cannot see; with `may_break_glass`, it
/// also holds the break-glass ability on `MAIN`.
pub(crate) fn responder_home(may_break_glass: bool) -> (Home, Arc<SetClock>, EntityId) {
    responder_on(&RamDisk::new(), may_break_glass)
}

pub(super) fn responder_on(
    disk: &RamDisk,
    may_break_glass: bool,
) -> (Home, Arc<SetClock>, EntityId) {
    let clock = Arc::new(SetClock(AtomicI64::new(1_000_000)));
    let config = HomeConfig::new(worth_id::HomeId::from_bytes([9; 16]), clock.clone());
    let home = Home::open(RamMedia::new(disk), schema(), config).unwrap().0;
    admit(&home, principal(RESPONDER), SCOPE, &[Ability::Read]);
    if may_break_glass {
        home.act(MAIN, |tx| {
            tx.grant(&Grant::allow(
                EntityId::new(TableId::new(95), 1, 0),
                principal(RESPONDER),
                Rights::of(&[Ability::BreakGlass]),
                GrantTarget::Branch(MAIN),
            ))
        })
        .unwrap();
    }
    let sealed = home
        .act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SEALED)?;
            tx.put(node, LABEL, vec![text("incident"), Value::Int(1)])?;
            Ok(node)
        })
        .unwrap()
        .0;
    (home, clock, sealed)
}

pub(crate) fn request(ttl: Duration) -> BreakGlassRequest {
    BreakGlassRequest {
        principal: principal(RESPONDER),
        branch: MAIN,
        target: GrantTarget::Scope(SEALED),
        rights: Rights::of(&[Ability::Read]),
        purpose: None,
        ttl,
        reason: BreakGlassReason::new("pager: incident 42").unwrap(),
    }
}

pub(crate) fn sees(home: &Home, node: EntityId) -> bool {
    sees_on(home, MAIN, node)
}

fn sees_on(home: &Home, branch: BranchId, node: EntityId) -> bool {
    let view = home.view(branch, principal(RESPONDER), None).unwrap();
    view.get(node, LABEL).unwrap().is_some()
}

#[test]
fn an_inert_branch_cannot_install_an_emergency_grant() {
    let (home, _, sealed) = responder_home(false);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(95), 2, 0),
            principal(RESPONDER),
            Rights::of(&[Ability::Enter, Ability::BreakGlass]),
            GrantTarget::Branch(fork),
        ))
    })
    .unwrap();
    let on_fork = BreakGlassRequest {
        branch: fork,
        ..request(TTL)
    };
    assert!(matches!(
        home.activate_break_glass(&on_fork),
        Err(Error::EffectPosture { .. })
    ));
    assert!(!sees_on(&home, fork, sealed));
    assert!(!sees(&home, sealed), "never on MAIN");
}

#[test]
fn breaking_glass_needs_the_ability_a_reason_and_a_bounded_time() {
    let (home, _, sealed) = responder_home(false);
    let refused = home.activate_break_glass(&request(TTL)).unwrap_err();
    assert!(
        matches!(
            refused,
            Error::Authz(worth_authz::Error::MissingRight {
                ability: Ability::BreakGlass,
                ..
            })
        ),
        "{refused:?}"
    );
    let (home, _, _) = responder_home(true);
    assert!(BreakGlassReason::new("  ").is_err());
    let fractional = [Duration::from_nanos(500), Duration::from_nanos(1_500)];
    let bounds = [Duration::ZERO, Duration::from_secs(24 * 60 * 60 + 1)];
    for ttl in bounds.into_iter().chain(fractional) {
        let refused = home.activate_break_glass(&request(ttl)).unwrap_err();
        assert_eq!(refused.spec().code, "REL_BREAK_GLASS", "{ttl:?}");
    }
    assert!(
        home.effects().unwrap().is_empty(),
        "no refusal lands an audit"
    );
    assert!(!sees(&home, sealed));
}

#[test]
fn an_elevation_discloses_until_it_lapses_and_a_clock_set_back_never_restores_it() {
    let (home, clock, sealed) = responder_home(true);
    let watch = home.watch_posture();
    let before = home.posture(MAIN, principal(RESPONDER)).unwrap();
    assert!(!sees(&home, sealed));
    let elevation = home.activate_break_glass(&request(TTL)).unwrap();
    assert_eq!(elevation.grant.emergency_branch(), Some(MAIN));
    assert!(
        sees(&home, sealed),
        "the elevation discloses the sealed row"
    );
    let elevated = home.posture(MAIN, principal(RESPONDER)).unwrap();
    assert_ne!(elevated, before);
    let (changes, _) = watch.poll().unwrap();
    assert!(changes.iter().any(|change| change.authority));
    let pinned = home.view(MAIN, principal(RESPONDER), None).unwrap();

    clock.shift(61_000_000);
    let head = home.branch(MAIN).unwrap().head();
    assert!(!sees(&home, sealed), "lapsed with no commit");
    assert_ne!(home.posture(MAIN, principal(RESPONDER)).unwrap(), elevated);
    assert_ne!(
        pinned.posture().unwrap(),
        home.posture(MAIN, principal(RESPONDER)).unwrap()
    );

    clock.shift(-30_000_000);
    assert!(!sees(&home, sealed), "a clock set back never restores it");
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn no_undo_or_revert_passes_an_elevations_audit() {
    let (home, _, _) = responder_home(true);
    let elevation = home.activate_break_glass(&request(TTL)).unwrap();
    let commit = elevation.receipt.commit().expect("the elevation commits");
    let [effect] = elevation.receipt.effects() else {
        panic!("one audit record");
    };
    let record = home.effect(*effect).unwrap();
    assert_eq!(record.state(), EffectState::Completed);
    assert!(!record.is_dispatchable());
    let AuditEffect::Elevated(audit) = AuditEffect::of(record.intent()).unwrap() else {
        panic!("an elevation audit");
    };
    assert_eq!(audit.principal, principal(RESPONDER));
    assert_eq!(audit.grant, elevation.grant.id());
    assert_eq!(audit.reason, "pager: incident 42");
    assert_eq!(audit.expires, elevation.grant.expires_at().unwrap());

    let undone = home
        .undo(&home.expected_head(MAIN).unwrap(), None)
        .unwrap_err();
    assert!(
        matches!(undone, Error::EffectAlreadySent { effect: e } if e == *effect),
        "{undone:?}"
    );
    let reverted = home
        .revert_commit(MAIN, commit, ReplayActor::System, None)
        .unwrap_err();
    assert!(
        matches!(reverted, Error::ExternalEffectCannotRewind { commit: c, .. } if c == commit),
        "{reverted:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), commit);
}

#[test]
fn an_ordinary_action_cannot_forge_an_audit_record() {
    let (home, _, _) = responder_home(true);
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.enqueue_effect(EffectIntent {
        destination: AUDIT_DESTINATION,
        operation: 1,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[0])),
        max_sends: None,
    });
    let refused = home.commit(tx).into_result().unwrap_err();
    assert_eq!(refused.spec().code, "REL_BREAK_GLASS", "{refused:?}");
    assert!(home.effects().unwrap().is_empty());
}
