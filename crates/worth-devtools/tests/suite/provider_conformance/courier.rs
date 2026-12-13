//! A provider that executes whatever its fence lets through, with at most
//! one defect. It never removes duplicates by key, so a defect in its
//! answers shows in what it executes.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::{Mutex, MutexGuard, PoisonError};

use worth_devtools::ProviderBench;
use worth_query_host::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, IdempotencyKey, Probe, ReconcileOutcome,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Defect {
    None,
    /// Answers every question `StillUncertain`.
    NeverSure,
    /// Takes an empty lookup as proof, and closes nothing.
    ClosesNothing,
    /// Closes only the last generation it was asked about.
    ClosesOneGeneration,
    /// Closes the retries along with the sends it was asked about.
    ClosesRetries,
    /// Refuses every other operation until a closed one has executed.
    StallsBehindClosed,
    /// Denies every send whose reply was lost.
    ForgetsExecutions,
    /// Denies a send once it has confirmed it.
    ForgetsConfirmed,
    /// Reports a send it has executed as failed.
    FailsExecuted,
    /// Confirms a send it has not executed.
    ConfirmsUnexecuted,
    /// Completes a send that is still queued.
    CompletesQueued,
    /// Executes a queued send when asked about it.
    ExecutesOnQuestion,
    /// Ignores the request to hold a send.
    HoldsNothing,
    /// Drops the sends it held.
    DropsHeld,
}

struct Parcel {
    executions: u64,
    confirmed: bool,
    /// The generations that may no longer execute; none is numbered 0.
    closed: RangeInclusive<u64>,
}

impl Default for Parcel {
    fn default() -> Self {
        Self {
            executions: 0,
            confirmed: false,
            closed: 0..=0,
        }
    }
}

#[derive(Default)]
struct State {
    parcels: BTreeMap<IdempotencyKey, Parcel>,
    /// The closed operation every other one waits for.
    stalled_by: Option<IdempotencyKey>,
    hold: bool,
    held: Vec<(IdempotencyKey, u64)>,
}

impl State {
    fn arrive(&mut self, (key, generation): (IdempotencyKey, u64)) -> DriverOutcome {
        let parcel = self.parcels.entry(key).or_default();
        let stalled = self.stalled_by.is_some_and(|other| other != key);
        if stalled || parcel.closed.contains(&generation) {
            return DriverOutcome::Uncertain;
        }
        self.stalled_by = None;
        parcel.executions += 1;
        DriverOutcome::Completed
    }

    fn deliver(&mut self) {
        for send in std::mem::take(&mut self.held) {
            self.arrive(send);
        }
    }
}

pub struct Courier {
    defect: Defect,
    state: Mutex<State>,
}

impl Courier {
    pub fn new(defect: Defect) -> Self {
        let state = Mutex::default();
        Self { defect, state }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl EffectDriver for Courier {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        let sent = (*send.key(), send.attempt().generation());
        let mut state = self.state();
        if !std::mem::take(&mut state.hold) {
            return match (self.defect, state.arrive(sent)) {
                (Defect::FailsExecuted, DriverOutcome::Completed) => DriverOutcome::Failed,
                (_, outcome) => outcome,
            };
        }
        state.held.push(sent);
        if self.defect == Defect::CompletesQueued {
            return DriverOutcome::Completed;
        }
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        let through = probe.through_generation();
        let mut state = self.state();
        if self.defect == Defect::ExecutesOnQuestion {
            state.deliver();
        }
        let parcel = state.parcels.entry(*probe.key()).or_default();
        if self.defect == Defect::NeverSure {
            return ReconcileOutcome::StillUncertain;
        }
        let forgotten = self.defect == Defect::ForgetsExecutions
            || self.defect == Defect::ForgetsConfirmed && parcel.confirmed;
        if self.defect == Defect::ConfirmsUnexecuted || parcel.executions > 0 && !forgotten {
            parcel.confirmed = true;
            return ReconcileOutcome::Confirmed;
        }
        let closed = match self.defect {
            Defect::ClosesNothing => 0..=0,
            Defect::ClosesOneGeneration => through..=through,
            Defect::ClosesRetries => 1..=through + 10,
            Defect::None
            | Defect::NeverSure
            | Defect::StallsBehindClosed
            | Defect::ForgetsExecutions
            | Defect::ForgetsConfirmed
            | Defect::FailsExecuted
            | Defect::ConfirmsUnexecuted
            | Defect::CompletesQueued
            | Defect::ExecutesOnQuestion
            | Defect::HoldsNothing
            | Defect::DropsHeld => 1..=through,
        };
        parcel.closed = closed;
        if self.defect == Defect::StallsBehindClosed {
            state.stalled_by.get_or_insert(*probe.key());
        }
        ReconcileOutcome::ProvenNotExecuted
    }
}

impl ProviderBench for Courier {
    fn hold_next_send(&self) {
        self.state().hold = self.defect != Defect::HoldsNothing;
    }

    fn deliver_held(&self) {
        let mut state = self.state();
        if self.defect == Defect::DropsHeld {
            state.held.clear();
        }
        state.deliver();
    }

    fn executions(&self, key: &IdempotencyKey) -> u64 {
        let state = self.state();
        state.parcels.get(key).map_or(0, |parcel| parcel.executions)
    }
}
