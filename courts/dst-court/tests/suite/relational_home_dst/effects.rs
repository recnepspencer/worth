//! The outbound effect ledger: effects driven through a scripted driver,
//! completed by inbound reports, and cancelled (never resent) by undo.

use std::sync::Mutex;

use dst_court::Trace;
use worth_home::{Dispatch, EffectDriver, Probe};
use worth_id::BranchId;
use worth_relational::{DriverOutcome, EffectIntent, Inbound, ReconcileOutcome, MAIN};

use super::checks::effect_state;
use super::model::Effect;
use super::{attempt_after, must, Crash, Sim};

/// The scheduler chooses a lane. Check each observed provider call
/// against the pre-turn model and apply only its scripted answer.
struct Driver {
    send: DriverOutcome,
    question: ReconcileOutcome,
    called: Mutex<Option<(u64, bool)>>,
}
impl EffectDriver for Driver {
    fn dispatch(&self, s: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        assert!(self
            .called
            .lock()
            .expect("provider call recording")
            .replace((s.pin().effect(), true))
            .is_none());
        self.send
    }
    fn reconcile(&self, q: &Probe<'_>) -> ReconcileOutcome {
        assert!(self
            .called
            .lock()
            .expect("provider call recording")
            .replace((q.pin().effect(), false))
            .is_none());
        self.question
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

pub(super) fn drive(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let limit = sim.rng.range(1, 4);
    for _ in 0..limit {
        let send = *sim
            .rng
            .pick(&[
                DriverOutcome::Accepted,
                DriverOutcome::Completed,
                DriverOutcome::Uncertain,
                DriverOutcome::Failed,
            ])
            .expect("dispatch outcomes are nonempty");
        let question = *sim
            .rng
            .pick(&[
                ReconcileOutcome::StillUncertain,
                ReconcileOutcome::Confirmed,
                ReconcileOutcome::ProvenNotExecuted,
            ])
            .expect("question outcomes are nonempty");
        let driver = Driver {
            send,
            question,
            called: Mutex::new(None),
        };
        let result = sim.home().drive_effects(&driver, 1);
        let call = driver.called.into_inner().expect("provider call recording");
        trace.op(
            step,
            format_args!("drive {call:?} dispatch={send:?} question={question:?}"),
        );
        let mut after = sim.model.clone();
        if let Some((id, sending)) = call {
            assert_eq!(after.origins[&id], MAIN, "only MAIN may contact a provider");
            let before = after.effects[&id];
            let next = if sending {
                assert_eq!(before, Effect::Pending);
                state_of(send)
            } else {
                assert!(matches!(
                    before,
                    Effect::Accepted | Effect::Uncertain | Effect::InFlight
                ));
                match question {
                    ReconcileOutcome::Confirmed => Effect::Completed,
                    ReconcileOutcome::StillUncertain => Effect::Uncertain,
                    ReconcileOutcome::ProvenNotExecuted => Effect::Pending,
                }
            };
            after.effects.insert(id, next);
        }
        let report = attempt_after(result, &after)
            .map_err(|crash| Crash {
                loose: true,
                ..crash
            })?
            .expect("drive");
        assert_eq!(
            report.dispatched,
            usize::from(matches!(call, Some((_, true))))
        );
        assert_eq!(
            report.reconciled,
            usize::from(matches!(call, Some((_, false))))
        );
        assert_eq!(
            report.uncertain,
            usize::from(send == DriverOutcome::Uncertain) * report.dispatched
        );
        sim.model = after;
        // A preview never sends. Exercise the undo barrier while the
        // just-sent work is still in MAIN's current undo group.
        if let Some((id, true)) = call
            && sim.model.undo_span(MAIN).is_some_and(|(span, _)| {
                sim.model
                    .owned_effects(MAIN, &span)
                    .any(|effect| effect == id)
            })
        {
            super::history::undo(sim, MAIN, step, trace)?;
        }
        if call.is_none() {
            break;
        }
    }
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
        .expect("callback outcomes are nonempty");
    let observed = must(sim.home().effect(id), "effect")?;
    if !observed.is_dispatchable() {
        return Ok(MAIN);
    }
    let key = observed.intent().key(sim.home().home_id());
    let pin = must(sim.home().effect_pin(id, &key), "pin")?;
    if outcome != ReconcileOutcome::Confirmed {
        trace.op(
            step,
            format_args!("lookup pin refuses {outcome:?} for {id}"),
        );
        let result = attempt_after(sim.home().report(pin, outcome), &sim.model)?;
        assert!(matches!(
            result,
            Err(worth_relational::Error::EffectPinMismatch { .. })
        ));
        assert_eq!(must(sim.home().effect(id), "unchanged")?, observed);
        return Ok(MAIN);
    }
    let state = sim.model.effects[&id];
    use Effect as S;
    let expected = match state {
        S::Pending if observed.generation() > 0 => Err("conflicting"),
        S::Pending => Err("retry"),
        S::Completed => Err("already"),
        S::Failed | S::Cancelled => Err("conflicting"),
        S::InFlight | S::Accepted | S::Uncertain => Ok(S::Completed),
    };
    trace.op(
        step,
        format_args!("report {id} ({state:?}) with {outcome:?}: expect {expected:?}"),
    );
    let mut after = sim.model.clone();
    if let Ok(next) = expected {
        after.effects.insert(id, next);
    }
    let answer = attempt_after(sim.home().report(pin, outcome), &after)?
        .unwrap_or_else(|error| panic!("report refused: {error:?}"));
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
            "report answered {} where the model expects {expected:?}",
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
