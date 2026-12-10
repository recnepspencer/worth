//! Provider reports reach the effect ledger through one pinned path, and
//! tier-two memo entries are bound to what their audience could see.

use cad_graph_court::{READER, SCOPE, TAG};
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_id::{EntityId, HomeId, TableId};
use worth_relational::{
    no_note, DriverOutcome, EffectDriver, EffectIntent, EffectPayload, EffectState, Error,
    IdempotencyKey, Inbound, MemoRequest, MemoTag, ReconcileOutcome, Reproducibility, MAIN,
};
use worth_value::{InlineBytes, Timestamp, Value};

use super::court_home::{face_in, Court};

struct Unsure;

impl EffectDriver for Unsure {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        DriverOutcome::Uncertain
    }
}

struct Sure;

impl EffectDriver for Sure {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        DriverOutcome::Completed
    }
}

fn enqueue(court: &Court) -> u64 {
    court
        .home
        .act(MAIN, |tx| {
            face_in(tx, SCOPE, 1)?;
            tx.enqueue_effect(EffectIntent {
                destination: 4,
                operation: 2,
                payload: EffectPayload::Inline(InlineBytes::from_array(&[7])),
            });
            Ok(())
        })
        .unwrap()
        .1
        .effects()[0]
}

#[test]
fn a_report_before_the_effect_was_claimed_is_left_for_a_retry() {
    let court = Court::new();
    let effect = enqueue(&court);
    let pin = court.home.effect_pin(effect).unwrap();
    let early = court
        .home
        .complete_effect(pin, ReconcileOutcome::Confirmed)
        .unwrap();
    assert_eq!(early, Inbound::RetryBeforeAcceptance);
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Pending
    );
}

#[test]
fn a_proven_not_executed_report_makes_an_uncertain_effect_sendable_again() {
    let court = Court::new();
    let effect = enqueue(&court);
    court.home.drive_effects(&Unsure, 10).unwrap();
    let pin = court.home.effect_pin(effect).unwrap();
    assert_eq!(
        court
            .home
            .complete_effect(pin, ReconcileOutcome::StillUncertain)
            .unwrap(),
        Inbound::AlreadyRecorded
    );
    assert!(matches!(
        court
            .home
            .complete_effect(pin, ReconcileOutcome::ProvenNotExecuted)
            .unwrap(),
        Inbound::Recorded(_)
    ));
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Pending
    );
    let drive = court.home.drive_effects(&Sure, 10).unwrap();
    assert_eq!(
        drive.dispatched, 1,
        "the proven-unsent effect is sent again"
    );
    assert_eq!(
        court
            .home
            .complete_effect(pin, ReconcileOutcome::ProvenNotExecuted)
            .unwrap(),
        Inbound::ConflictingReport {
            recorded: EffectState::Completed
        }
    );
    assert_eq!(
        court
            .home
            .complete_effect(pin, ReconcileOutcome::Confirmed)
            .unwrap(),
        Inbound::AlreadyRecorded
    );
}

#[test]
fn a_report_pinned_to_another_home_or_incarnation_is_refused() {
    let court = Court::new();
    let effect = enqueue(&court);
    court.home.drive_effects(&Unsure, 10).unwrap();
    let pin = court.home.effect_pin(effect).unwrap();
    let elsewhere = worth_relational::EffectPin {
        home: HomeId::from_bytes([9; 16]),
        ..pin
    };
    let earlier = worth_relational::EffectPin {
        incarnation: worth_id::HomeIncarnation::new(pin.incarnation.get() + 1),
        ..pin
    };
    for wrong in [elsewhere, earlier] {
        assert!(matches!(
            court.home.complete_effect(wrong, ReconcileOutcome::Confirmed),
            Err(Error::EffectPinMismatch { effect: id }) if id == effect
        ));
    }
    assert_eq!(
        court.home.effect(effect).unwrap().state(),
        EffectState::Uncertain
    );
}

pub(super) const RECIPE: u64 = 77;
pub(super) const LIMITED: EntityId = EntityId::new(TableId::new(99), 30, 0);
const LAPSING: EntityId = EntityId::new(TableId::new(98), 30, 0);

pub(super) fn tags(view: &worth_relational::ReadView, face: EntityId) -> Result<Vec<Value>, Error> {
    Ok(view
        .get(face, TAG)?
        .map(|_| vec![Value::Bool(true)])
        .unwrap_or_default())
}

#[test]
fn a_memo_entry_is_reused_only_by_the_same_audience_with_the_same_rights() {
    let court = Court::new();
    let face = court.face(3);
    let exact = MemoRequest::new(RECIPE, [1; 32], Reproducibility::Exact);
    let view = court.home.view(MAIN, READER, None).unwrap();
    let memo = |view: &worth_relational::ReadView, request| {
        court
            .home
            .memoized(view, request, |view| tags(view, face))
            .unwrap()
            .1
    };
    assert_eq!(memo(&view, exact), MemoTag::Produced);
    assert_eq!(memo(&view, exact), MemoTag::Reused);
    assert_eq!(
        memo(&view, exact.require_fresh_occurrence(true)),
        MemoTag::Produced
    );
    let seeded = MemoRequest::new(RECIPE, [1; 32], Reproducibility::Seeded(5));
    assert_eq!(memo(&view, seeded), MemoTag::Produced);
    let observed = MemoRequest::new(RECIPE, [1; 32], Reproducibility::Observational);
    assert_eq!(memo(&view, observed), MemoTag::Produced);
    assert_eq!(
        memo(&view, observed),
        MemoTag::Produced,
        "an observation is fresh by default"
    );

    let other = court.home.view(MAIN, LIMITED, None).unwrap();
    assert_eq!(
        memo(&other, exact),
        MemoTag::Produced,
        "another principal never reuses it"
    );
    let grant = court.admit(LIMITED, &[Ability::Read]);
    let granted = court.home.view(MAIN, LIMITED, None).unwrap();
    assert_eq!(memo(&granted, exact), MemoTag::Produced);
    assert_eq!(memo(&granted, exact), MemoTag::Reused);
    court.revoke(grant);
    let revoked = court.home.view(MAIN, LIMITED, None).unwrap();
    assert_eq!(
        memo(&revoked, exact),
        MemoTag::Produced,
        "a revocation never reuses it"
    );
}

#[test]
fn a_memo_entry_is_not_reused_once_an_expiring_grant_has_lapsed() {
    let court = Court::new();
    let face = court.face(3);
    let lapse = Timestamp::from_unix_micros(9_000_000);
    court
        .home
        .act(MAIN, |tx| {
            tx.set_principal(LIMITED, true)?;
            tx.grant(
                &Grant::allow(
                    LAPSING,
                    LIMITED,
                    Rights::of(&[Ability::Read]),
                    GrantTarget::Scope(SCOPE),
                )
                .expiring_at(lapse),
            )
        })
        .unwrap();
    let request = MemoRequest::new(RECIPE, [2; 32], Reproducibility::Exact);
    let memo = || {
        let view = court.home.view(MAIN, LIMITED, None).unwrap();
        court
            .home
            .memoized(&view, request, |view| tags(view, face))
            .unwrap()
    };
    let (before, tag) = memo();
    assert_eq!((before, tag), (vec![Value::Bool(true)], MemoTag::Produced));
    assert_eq!(memo().1, MemoTag::Reused);
    court
        .clock
        .advance(std::time::Duration::from_secs(10))
        .unwrap();
    let (after, tag) = memo();
    assert_eq!((after, tag), (Vec::new(), MemoTag::Produced));
}

const BRANCH_READ: EntityId = EntityId::new(TableId::new(98), 31, 0);

fn exact(seed: u8) -> MemoRequest {
    MemoRequest::new(RECIPE, [seed; 32], Reproducibility::Exact)
}

#[test]
fn a_memo_entry_made_on_main_is_not_reused_on_a_fork_clamped_to_nothing() {
    let court = Court::new();
    let face = court.face(3);
    court
        .home
        .act(MAIN, |tx| {
            tx.set_principal(LIMITED, true)?;
            tx.grant(&Grant::allow(
                BRANCH_READ,
                LIMITED,
                Rights::of(&[Ability::Read]),
                GrantTarget::Branch(MAIN),
            ))
        })
        .unwrap();
    let clamped = court
        .home
        .fork(
            MAIN,
            worth_relational::ForkPlan {
                durability: worth_relational::DurabilityPolicy::PowerLossDurable,
                ceiling: worth_relational::ForkGrantCeiling::nothing(),
                protection: worth_relational::ForkProtection::Inherit,
            },
            no_note,
        )
        .unwrap();
    let on = |branch| {
        let view = court.home.view(branch, LIMITED, None).unwrap();
        court
            .home
            .memoized(&view, exact(3), |view| tags(view, face))
            .unwrap()
    };
    assert_eq!(on(MAIN), (vec![Value::Bool(true)], MemoTag::Produced));
    assert_eq!(
        on(clamped),
        (Vec::new(), MemoTag::Produced),
        "the fork sees nothing"
    );
}

#[test]
fn a_view_taken_before_a_revocation_never_poisons_the_memo_for_later_views() {
    let court = Court::new();
    let face = court.face(3);
    let grant = court.admit(LIMITED, &[Ability::Read]);
    let stale = court.home.view(MAIN, LIMITED, None).unwrap();
    court.revoke(grant);
    let produced = court
        .home
        .memoized(&stale, exact(4), |view| tags(view, face));
    assert_eq!(
        produced.unwrap(),
        (vec![Value::Bool(true)], MemoTag::Produced)
    );
    let fresh = court.home.view(MAIN, LIMITED, None).unwrap();
    let after = court
        .home
        .memoized(&fresh, exact(4), |view| tags(view, face));
    assert_eq!(after.unwrap(), (Vec::new(), MemoTag::Produced));
}

#[test]
fn a_historical_view_is_not_answered_from_an_entry_made_behind_an_earlier_head() {
    let court = Court::new();
    let face = court.face(3);
    let at = court.home.branch(MAIN).unwrap().head();
    let memo = || {
        let view = court.home.view(MAIN, READER, Some(at)).unwrap();
        court
            .home
            .memoized(&view, exact(5), |view| tags(view, face))
            .unwrap()
            .1
    };
    assert_eq!(memo(), MemoTag::Produced);
    assert_eq!(memo(), MemoTag::Reused);
    court.face(4);
    assert_eq!(
        memo(),
        MemoTag::Produced,
        "the head that fences the view moved"
    );
}
