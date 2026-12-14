//! A reference provider: each key executes once, and a question closes
//! every send it covers before it is answered.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use worth_query_host::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, IdempotencyKey, Probe, ReconcileOutcome,
};

use super::ProviderBench;

#[derive(Clone, Copy, Default)]
struct Operation {
    executed: bool,
    /// No send of this generation or an earlier one may execute.
    closed_through: u64,
}

#[derive(Default)]
struct State {
    operations: BTreeMap<IdempotencyKey, Operation>,
    to_hold: usize,
    held: Vec<(IdempotencyKey, u64)>,
}

impl State {
    /// A send reaches the provider.
    fn arrive(&mut self, key: IdempotencyKey, generation: u64) -> DriverOutcome {
        let operation = self.operations.entry(key).or_default();
        if operation.executed {
            return DriverOutcome::Completed;
        }
        if generation <= operation.closed_through {
            return DriverOutcome::Uncertain;
        }
        operation.executed = true;
        DriverOutcome::Completed
    }
}

/// An in-memory provider with the fence the effect ledger relies on: it
/// remembers, for each key, whether it executed and the highest generation
/// it has closed. It passes [`check_provider`](super::check_provider).
#[derive(Default)]
pub struct SandboxProvider {
    state: Mutex<State>,
}

impl SandboxProvider {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl EffectDriver for SandboxProvider {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        let (key, generation) = (*send.key(), send.attempt().generation());
        let mut state = self.state();
        if let Some(left) = state.to_hold.checked_sub(1) {
            state.to_hold = left;
            state.held.push((key, generation));
            return DriverOutcome::Uncertain;
        }
        state.arrive(key, generation)
    }

    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        let mut state = self.state();
        let operation = state.operations.entry(*probe.key()).or_default();
        if operation.executed {
            return ReconcileOutcome::Confirmed;
        }
        operation.closed_through = operation.closed_through.max(probe.through_generation());
        ReconcileOutcome::ProvenNotExecuted
    }
}

impl ProviderBench for SandboxProvider {
    fn hold_next_send(&self) {
        self.state().to_hold += 1;
    }

    fn deliver_held(&self) {
        let mut state = self.state();
        for (key, generation) in std::mem::take(&mut state.held) {
            state.arrive(key, generation);
        }
    }

    fn executions(&self, key: &IdempotencyKey) -> u64 {
        let state = self.state();
        u64::from(
            state
                .operations
                .get(key)
                .is_some_and(|known| known.executed),
        )
    }
}
