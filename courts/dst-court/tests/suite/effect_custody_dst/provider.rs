//! A provider on an unreliable network. It executes a send at most once
//! and never after closing it, unless it lies about the closing. It
//! never deduplicates by key, so a second execution is the ledger's
//! fault or its own lie, and is counted.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use dst_court::Rng;
use worth_home::{Dispatch, EffectDriver, EffectPin, Probe};
use worth_relational::{DriverOutcome, EffectIntent, IdempotencyKey, ReconcileOutcome};
use worth_store::RamDisk;
use worth_value::ManualClock;

use crate::suite::coverage::Coverage;

/// Longer than any claim or question stays reserved.
const PAST_THE_LEASE: Duration = Duration::from_secs(5);

/// What happens to one send, and to the reply about it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OnSend {
    Execute,
    ExecuteUnheard,
    ExecuteSlowly,
    Queue,
    Accept,
    Reject,
    PowerLoss { executed: bool },
}

/// What happens to one question, and to its answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OnQuestion {
    Answer,
    AnswerUnheard,
    AnswerSlowly,
    PowerLoss,
    /// Admits it does not know, and closes nothing.
    Unsure,
    /// Claims nothing executed while its queue can still execute.
    Lie,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Script {
    pub(super) send: OnSend,
    pub(super) question: OnQuestion,
}

impl Script {
    pub(super) const RELIABLE: Self = Self {
        send: OnSend::Execute,
        question: OnQuestion::Answer,
    };

    pub(super) fn draw(rng: &mut Rng, lies: bool) -> Self {
        let send = match rng.weighted(&[1, 2, 1, 8, 4, 1, 2]) {
            0 => OnSend::Execute,
            1 => OnSend::ExecuteUnheard,
            2 => OnSend::ExecuteSlowly,
            3 => OnSend::Queue,
            4 => OnSend::Accept,
            5 => OnSend::Reject,
            _ => OnSend::PowerLoss {
                executed: rng.chance(1, 2),
            },
        };
        let question = match rng.weighted(&[8, 2, 1, 1, 2, if lies { 6 } else { 0 }]) {
            0 => OnQuestion::Answer,
            1 => OnQuestion::AnswerUnheard,
            2 => OnQuestion::AnswerSlowly,
            3 => OnQuestion::PowerLoss,
            4 => OnQuestion::Unsure,
            _ => OnQuestion::Lie,
        };
        Self { send, question }
    }
}

/// What the provider knows of one key, and what it told the home.
#[derive(Clone, Default)]
pub(super) struct Operation {
    /// Every send, oldest first, with the pin its reply would carry.
    pub(super) sent: Vec<(u64, EffectPin)>,
    queued: Vec<u64>,
    pub(super) executed: Vec<u64>,
    pub(super) closed: u64,
    /// The highest generation the home was told is closed.
    pub(super) told_closed: u64,
    pub(super) rejected: bool,
    pub(super) lied: bool,
    /// Why the home must not contact the provider about this key again.
    pub(super) barred: Option<&'static str>,
}

impl Operation {
    /// A send reaches the provider, now or long after it was made.
    fn arrive(&mut self, generation: u64) -> DriverOutcome {
        if self.rejected {
            return DriverOutcome::Failed;
        }
        if generation <= self.closed {
            return DriverOutcome::Uncertain;
        }
        self.executed.push(generation);
        DriverOutcome::Completed
    }

    fn check_contact(&self, key: &IdempotencyKey) {
        if let Some(reason) = self.barred {
            panic!("operation {} was contacted: {reason}", key.operation);
        }
    }
}

struct State {
    script: Script,
    operations: BTreeMap<IdempotencyKey, Operation>,
    tally: Coverage,
}

pub(super) struct Network {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    state: Mutex<State>,
}

impl Network {
    pub(super) fn new(disk: &RamDisk, clock: &Arc<ManualClock>) -> Self {
        Self {
            disk: disk.clone(),
            clock: clock.clone(),
            state: Mutex::new(State {
                script: Script::RELIABLE,
                operations: BTreeMap::new(),
                tally: Coverage::default(),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("no provider call panicked")
    }

    pub(super) fn follow(&self, script: Script) {
        self.state().script = script;
    }

    pub(super) fn operations(&self) -> BTreeMap<IdempotencyKey, Operation> {
        self.state().operations.clone()
    }

    pub(super) fn operation(&self, key: &IdempotencyKey) -> Operation {
        self.state()
            .operations
            .get(key)
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn bar(&self, key: IdempotencyKey, reason: &'static str) {
        let mut state = self.state();
        state
            .operations
            .entry(key)
            .or_default()
            .barred
            .get_or_insert(reason);
    }

    pub(super) fn take_tally(&self) -> Coverage {
        std::mem::take(&mut self.state().tally)
    }

    /// Queued sends reach the provider, each with probability `n` in `d`.
    pub(super) fn deliver(&self, rng: &mut Rng, (n, d): (u64, u64)) {
        let mut state = self.state();
        let State {
            operations, tally, ..
        } = &mut *state;
        for operation in operations.values_mut() {
            for generation in std::mem::take(&mut operation.queued) {
                if !rng.chance(n, d) {
                    operation.queued.push(generation);
                } else if operation.arrive(generation) == DriverOutcome::Uncertain {
                    tally.note("closed send arrived late");
                }
            }
            if operation.executed.len() > 1 {
                tally.note("double execution");
            }
        }
    }
}

impl EffectDriver for Network {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        let (key, generation) = (*send.key(), send.attempt().generation());
        let mut state = self.state();
        let State {
            script,
            operations,
            tally,
        } = &mut *state;
        let operation = operations.entry(key).or_default();
        operation.check_contact(&key);
        if let Some((earlier, pin)) = operation.sent.last() {
            assert!(
                generation > *earlier && operation.told_closed >= *earlier,
                "operation {} was sent as generation {generation} while generation {earlier} \
                 was only known closed through {}",
                key.operation,
                operation.told_closed
            );
            tally.note(if pin.effect() == send.pin().effect() {
                "resend by the same owner"
            } else {
                "send by a later owner"
            });
        }
        operation.sent.push((generation, send.pin()));
        match script.send {
            OnSend::Execute => operation.arrive(generation),
            OnSend::ExecuteUnheard => {
                operation.arrive(generation);
                DriverOutcome::Uncertain
            }
            OnSend::ExecuteSlowly => {
                tally.note("reply after the lease");
                self.clock.advance(PAST_THE_LEASE).expect("the clock runs");
                operation.arrive(generation)
            }
            OnSend::Queue => {
                operation.queued.push(generation);
                DriverOutcome::Uncertain
            }
            OnSend::Accept => {
                operation.queued.push(generation);
                DriverOutcome::Accepted
            }
            OnSend::Reject => {
                if operation.executed.is_empty() {
                    operation.rejected = true;
                }
                operation.arrive(generation)
            }
            OnSend::PowerLoss { executed } => {
                tally.note("power loss after a send");
                if executed {
                    operation.arrive(generation);
                } else {
                    operation.queued.push(generation);
                }
                self.disk.crash();
                DriverOutcome::Completed
            }
        }
    }

    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        let (key, through) = (*probe.key(), probe.through_generation());
        let mut state = self.state();
        let State {
            script,
            operations,
            tally,
        } = &mut *state;
        let operation = operations.entry(key).or_default();
        operation.check_contact(&key);
        if script.question == OnQuestion::Unsure {
            return ReconcileOutcome::StillUncertain;
        }
        if !operation.executed.is_empty() {
            if script.question == OnQuestion::PowerLoss {
                self.disk.crash();
            }
            return ReconcileOutcome::Confirmed;
        }
        if script.question == OnQuestion::Lie {
            operation.lied = true;
        } else {
            operation.closed = operation.closed.max(through);
        }
        match script.question {
            OnQuestion::AnswerUnheard => return ReconcileOutcome::StillUncertain,
            OnQuestion::PowerLoss => {
                tally.note("power loss after a question");
                self.disk.crash();
                return ReconcileOutcome::ProvenNotExecuted;
            }
            OnQuestion::AnswerSlowly => {
                tally.note("answer after the lease");
                self.clock.advance(PAST_THE_LEASE).expect("the clock runs");
            }
            OnQuestion::Answer | OnQuestion::Unsure | OnQuestion::Lie => {}
        }
        operation.told_closed = operation.told_closed.max(through);
        ReconcileOutcome::ProvenNotExecuted
    }
}
