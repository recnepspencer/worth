//! Stands between the ledger and the provider, and holds each answer
//! against what had taken effect when it was given.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use worth_query_open::RamDisk;
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, IdempotencyKey, Probe, ReconcileOutcome,
};

use super::{ProviderBench, ProviderFault};

/// How often each question is put, so that asking again changes nothing.
const ASKS: usize = 3;

/// The last word on one operation that was not lost with the power.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Answer {
    Executed,
    Failed,
    /// No send so far has executed or will.
    Closed,
    Unknown,
}

#[derive(Default)]
struct Seen {
    /// Loses power under the next dispatch, after the provider answered.
    power_loss: Option<RamDisk>,
    held: bool,
    /// The ledger hears `StillUncertain` to every question.
    answers_lost: bool,
    operations: BTreeMap<IdempotencyKey, Answer>,
    sends: Vec<IdempotencyKey>,
    faults: Vec<ProviderFault>,
}

pub(super) struct Observer<'a, B> {
    provider: &'a B,
    seen: Mutex<Seen>,
}

impl<'a, B: ProviderBench> Observer<'a, B> {
    pub(super) fn new(provider: &'a B) -> Self {
        Self {
            provider,
            seen: Mutex::default(),
        }
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn hold(&self) {
        self.seen().held = true;
        self.provider.hold_next_send();
    }

    pub(super) fn deliver(&self) {
        self.provider.deliver_held();
        self.seen().held = false;
    }

    pub(super) fn lose_power(&self, disk: &RamDisk) {
        self.seen().power_loss = Some(disk.clone());
    }

    pub(super) fn lose_answers(&self, lost: bool) {
        self.seen().answers_lost = lost;
    }

    /// Operations the provider has been called about.
    pub(super) fn operations(&self) -> usize {
        self.seen().operations.len()
    }

    /// The operation of each dispatch, oldest first.
    pub(super) fn sends(&self) -> Vec<IdempotencyKey> {
        self.seen().sends.clone()
    }

    pub(super) fn answer(&self, key: &IdempotencyKey) -> Answer {
        let answer = self.seen().operations.get(key).copied();
        answer.unwrap_or(Answer::Unknown)
    }

    pub(super) fn fault(&self, fault: ProviderFault) {
        let mut seen = self.seen();
        if !seen.faults.contains(&fault) {
            seen.faults.push(fault);
        }
    }

    pub(super) fn faults(self) -> Vec<ProviderFault> {
        let seen = self.seen.into_inner();
        seen.unwrap_or_else(PoisonError::into_inner).faults
    }

    pub(super) fn executions(&self, key: &IdempotencyKey) -> u64 {
        let executions = self.provider.executions(key);
        if executions > 1 {
            self.fault(ProviderFault::ExecutedTwice);
        }
        executions
    }

    /// Checks an answer against the operation's effect.
    fn check(&self, key: &IdempotencyKey, answer: Answer) {
        match (answer, self.executions(key) > 0) {
            (Answer::Executed, false) => self.fault(ProviderFault::ClaimedExecution),
            (Answer::Failed | Answer::Closed, true) => self.fault(ProviderFault::DeniedExecution),
            (Answer::Executed, true)
            | (Answer::Failed | Answer::Closed, false)
            | (Answer::Unknown, _) => {}
        }
    }

    fn ask(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        let before = self.executions(probe.key());
        let outcome = self.provider.reconcile(probe);
        if self.seen().held && self.executions(probe.key()) > before {
            self.fault(ProviderFault::QuestionExecuted);
        }
        self.check(probe.key(), answer_of(outcome));
        outcome
    }
}

fn answer_of(outcome: ReconcileOutcome) -> Answer {
    match outcome {
        ReconcileOutcome::Confirmed => Answer::Executed,
        ReconcileOutcome::ProvenNotExecuted => Answer::Closed,
        ReconcileOutcome::StillUncertain => Answer::Unknown,
    }
}

impl<B: ProviderBench> EffectDriver for Observer<'_, B> {
    fn dispatch(&self, send: &Dispatch<'_>, intent: &EffectIntent) -> DriverOutcome {
        let outcome = self.provider.dispatch(send, intent);
        let answer = match outcome {
            DriverOutcome::Completed => Answer::Executed,
            DriverOutcome::Failed => Answer::Failed,
            DriverOutcome::Accepted | DriverOutcome::Uncertain => Answer::Unknown,
        };
        self.check(send.key(), answer);
        let mut seen = self.seen();
        seen.sends.push(*send.key());
        let heard = match seen.power_loss.take() {
            Some(disk) => {
                disk.crash();
                Answer::Unknown
            }
            None => answer,
        };
        seen.operations.insert(*send.key(), heard);
        outcome
    }

    /// Answers with the provider's first reply, and checks the others too.
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        let first = self.ask(probe);
        for _ in 1..ASKS {
            self.ask(probe);
        }
        let mut seen = self.seen();
        seen.operations.insert(*probe.key(), answer_of(first));
        if seen.answers_lost {
            return ReconcileOutcome::StillUncertain;
        }
        first
    }
}
