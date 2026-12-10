//! The outbound effect ledger: effects driven through a scripted driver,
//! completed by inbound reports, and cancelled (never resent) by undo.

use std::sync::Mutex;

use dst_court::Trace;
use worth_id::BranchId;
use worth_relational::{
    DriverOutcome, EffectDriver, EffectIntent, IdempotencyKey, Inbound, ReconcileOutcome, MAIN,
};

use super::checks::effect_state;
use super::model::Effect;
use super::{attempt_after, must, Crash, Sim};

/// Answers dispatches and reconciliations from seeded scripts.
struct Driver {
    dispatch: Mutex<Vec<DriverOutcome>>,
    reconcile: Mutex<Vec<DriverOutcome>>,
}

impl EffectDriver for Driver {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        self.dispatch
            .lock()
            .expect("script")
            .pop()
            .expect("a scripted dispatch")
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        self.reconcile
            .lock()
            .expect("script")
            .pop()
            .expect("a scripted reconciliation")
    }
}

fn state_of(outcome: DriverOutcome) -> Effect {
    match outcome {
        DriverOutcome::Accepted => Effect::Accepted,
        DriverOutcome::Completed => Effect::Completed,
        DriverOutcome::Uncertain => Effect::Uncertain,
        DriverOutcome::Failed => Effect::Failed,
    }
}

/// Drives the ledger: every pending effect dispatched, then every
/// uncertain or orphaned claim (as the ledger stood before) reconciled.
pub(super) fn drive(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let limit = sim.rng.range(1, 4) as usize;
    let outcomes = [
        DriverOutcome::Accepted,
        DriverOutcome::Completed,
        DriverOutcome::Uncertain,
        DriverOutcome::Failed,
    ];
    let script = |sim: &mut Sim| -> Vec<DriverOutcome> {
        (0..limit)
            .map(|_| {
                *sim.rng
                    .pick(&outcomes)
                    .expect("a pick from a non-empty pool")
            })
            .collect()
    };
    let (dispatched, reconciled) = (script(sim), script(sim));
    let before = sim.model.effects.clone();
    let mut after = sim.model.clone();
    let pending: Vec<u64> = before
        .iter()
        .filter(|(_, state)| **state == Effect::Pending)
        .map(|(id, _)| *id)
        .take(limit)
        .collect();
    let uncertain: Vec<u64> = before
        .iter()
        .filter(|(_, state)| matches!(state, Effect::Uncertain | Effect::InFlight))
        .map(|(id, _)| *id)
        .take(limit)
        .collect();
    for (id, outcome) in pending.iter().zip(&dispatched) {
        after.effects.insert(*id, state_of(*outcome));
    }
    for (id, outcome) in uncertain.iter().zip(&reconciled) {
        after.effects.insert(*id, state_of(*outcome));
    }
    trace.op(step, format_args!("drive_effects limit={limit} dispatch {pending:?} as {dispatched:?}; reconcile {uncertain:?} as {reconciled:?}"));
    let reversed = |mut script: Vec<DriverOutcome>| {
        script.reverse();
        Mutex::new(script)
    };
    let driver = Driver {
        dispatch: reversed(dispatched.clone()),
        reconcile: reversed(reconciled),
    };
    let report =
        attempt_after(sim.home().drive_effects(&driver, limit), &after).map_err(|crash| Crash {
            loose: true,
            ..crash
        })?;
    let report = report.unwrap_or_else(|error| panic!("drive_effects refused: {error:?}"));
    assert_eq!(
        (report.dispatched, report.reconciled),
        (pending.len(), uncertain.len()),
        "what the drive touched"
    );
    let uncertain_dispatches = dispatched
        .iter()
        .take(pending.len())
        .filter(|outcome| **outcome == DriverOutcome::Uncertain)
        .count();
    assert_eq!(
        report.uncertain, uncertain_dispatches,
        "uncertain dispatches"
    );
    sim.model = after;
    Ok(MAIN)
}

/// A provider report about a random effect, decided against the ledger.
pub(super) fn complete(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let ids: Vec<u64> = sim.model.effects.keys().copied().collect();
    if ids.is_empty() {
        return drive(sim, step, trace);
    }
    let id = *sim.rng.pick(&ids).expect("a pick from a non-empty pool");
    let outcome = *sim
        .rng
        .pick(&[
            ReconcileOutcome::Confirmed,
            ReconcileOutcome::ProvenNotExecuted,
            ReconcileOutcome::StillUncertain,
        ])
        .expect("a pick from a non-empty pool");
    let state = sim.model.effects[&id];
    use Effect as S;
    use ReconcileOutcome as O;
    let expected = match (state, outcome) {
        (S::Pending, _) => Err("retry"),
        (S::Uncertain, O::StillUncertain)
        | (S::Completed, O::Confirmed | O::StillUncertain)
        | (S::Failed | S::Cancelled, O::ProvenNotExecuted | O::StillUncertain) => Err("already"),
        (S::Completed | S::Failed | S::Cancelled, _) => Err("conflicting"),
        (S::InFlight | S::Accepted | S::Uncertain, O::Confirmed) => Ok(S::Completed),
        (S::InFlight | S::Accepted | S::Uncertain, O::ProvenNotExecuted) => Ok(S::Pending),
        (S::InFlight | S::Accepted, O::StillUncertain) => Ok(S::Uncertain),
    };
    trace.op(
        step,
        format_args!("complete_effect {id} ({state:?}) with {outcome:?}: expect {expected:?}"),
    );
    let pin = must(sim.home().effect_pin(id), "effect_pin")?;
    let mut after = sim.model.clone();
    if let Ok(next) = expected {
        after.effects.insert(id, next);
    }
    let answer = attempt_after(sim.home().complete_effect(pin, outcome), &after)?
        .unwrap_or_else(|error| panic!("complete_effect refused: {error:?}"));
    match (answer, expected) {
        (Inbound::Recorded(_), Ok(_)) => sim.model = after,
        (Inbound::RetryBeforeAcceptance, Err("retry"))
        | (Inbound::AlreadyRecorded, Err("already")) => {}
        (Inbound::ConflictingReport { recorded }, Err("conflicting")) => assert_eq!(
            effect_state(recorded),
            state,
            "the conflicting report names the ledger"
        ),
        (answer, expected) => panic!(
            "complete_effect answered {} where the model expects {expected:?}",
            inbound_name(&answer)
        ),
    }
    Ok(MAIN)
}

fn inbound_name<R>(answer: &Inbound<R>) -> &'static str {
    match answer {
        Inbound::Recorded(_) => "Recorded",
        Inbound::AlreadyRecorded => "AlreadyRecorded",
        Inbound::RetryBeforeAcceptance => "RetryBeforeAcceptance",
        Inbound::ConflictingReport { .. } => "ConflictingReport",
    }
}
