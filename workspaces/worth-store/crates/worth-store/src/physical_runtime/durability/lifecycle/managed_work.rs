use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak};

mod start_port;
mod worker;
mod worker_pool;
#[cfg(test)]
mod worker_pool_tests;
pub(in crate::physical_runtime) use start_port::ExistingPhysicalMutationObservation;
use worker::run_worker;

use super::PhysicalMutationShutdown;
use crate::physical_runtime::{
    IndeterminatePhysicalMutation, PhysicalMutationHandle, PhysicalMutationIndeterminateStage,
    PhysicalMutationObservationCounters, PhysicalMutationTerminalClass,
    PhysicalMutationTerminalFact, PreparedPhysicalMutation,
};

pub(in crate::physical_runtime) struct PhysicalMutationRuntimeOwner {
    director: Weak<crate::physical_runtime::record_serving::RecordPublicationDirector>,
    state: Mutex<PhysicalMutationLifecycleState>,
    yieldpoint: super::yieldpoint::PhysicalMutationYieldpointOwner,
    worker_pool: Arc<worker_pool::MutationWorkerPool>,
}

#[derive(Clone)]
pub(in crate::physical_runtime) struct PhysicalMutationStartPort {
    owner: Weak<PhysicalMutationRuntimeOwner>,
    interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    orders_behind_pending_publication: bool,
    wal_commit_requirement: crate::physical_runtime::durability::WalCommitRequirement,
    pub(in crate::physical_runtime) successor_pin:
        Option<Arc<crate::physical_runtime::stability::durable_pins::SuccessorRootPin>>,
}

struct PhysicalMutationLifecycleState {
    accepting: bool,
    attempts: HashMap<
        crate::physical_runtime::PhysicalMutationIdentity,
        Arc<crate::physical_runtime::durability::mutation::PhysicalMutationAttempt>,
    >,
    workers: Vec<worker_pool::MutationWorker>,
    counters: PhysicalMutationObservationCounters,
    completed_unobserved: Vec<crate::physical_runtime::CompletedUnobservedPhysicalMutation>,
    completed_groups: HashSet<crate::physical_runtime::PhysicalDurabilityGroupIdentity>,
    data_writes: u64,
    data_bytes: u64,
    records: u64,
    peak_group_members: u64,
}

impl PhysicalMutationRuntimeOwner {
    pub(in crate::physical_runtime) fn new(
        director: Weak<crate::physical_runtime::record_serving::RecordPublicationDirector>,
    ) -> Arc<Self> {
        Arc::new(Self {
            director,
            state: Mutex::new(PhysicalMutationLifecycleState {
                accepting: true,
                attempts: HashMap::new(),
                workers: Vec::new(),
                counters: PhysicalMutationObservationCounters::default(),
                completed_unobserved: Vec::new(),
                completed_groups: HashSet::new(),
                data_writes: 0,
                data_bytes: 0,
                records: 0,
                peak_group_members: 0,
            }),
            yieldpoint: super::yieldpoint::PhysicalMutationYieldpointOwner::new(),
            worker_pool: Arc::default(),
        })
    }

    pub(in crate::physical_runtime) fn pause_at(
        &self,
        checkpoint: super::PhysicalMutationCheckpoint,
    ) -> super::PhysicalMutationPauseGate {
        self.yieldpoint.install(checkpoint)
    }

    pub(in crate::physical_runtime) fn reach_checkpoint(
        &self,
        checkpoint: super::PhysicalMutationCheckpoint,
    ) {
        self.yieldpoint.pause(checkpoint);
    }

    pub(in crate::physical_runtime) fn start_port(owner: &Arc<Self>) -> PhysicalMutationStartPort {
        PhysicalMutationStartPort {
            owner: Arc::downgrade(owner),
            interruption: None,
            orders_behind_pending_publication: false,
            wal_commit_requirement: Default::default(),
            successor_pin: None,
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "io-durability-worker thread-builder=1: Store owns this durability or mutation worker independently of parallel computation."
    )]
    fn start(
        self: &Arc<Self>,
        prepared: PreparedPhysicalMutation,
        anchored_step: Option<crate::physical_runtime::durability::ManagedPublicationRegistration>,
    ) -> PhysicalMutationHandle {
        let identity = prepared.mutation_identity();
        let mut state = self.state();
        if !state.accepting {
            let attempt =
                crate::physical_runtime::durability::mutation::PhysicalMutationAttempt::new(
                    &prepared,
                    Arc::downgrade(self),
                );
            if let Some(step) = anchored_step {
                attempt.register_publication_step(step);
            }
            attempt.mark_runtime_closing();
            let handle = PhysicalMutationHandle::new(&attempt);
            drop(state);
            self.settle_without_worker(
                attempt,
                prepared,
                crate::physical_runtime::PhysicalMutationProvenNoEffectCause::WorkerUnavailableBeforeGroupSeal,
            );
            return handle;
        }
        if let Some(existing) = state.attempts.get(&identity).cloned() {
            drop(state);
            if let Some(step) = anchored_step {
                existing.register_publication_step(step);
            }
            return PhysicalMutationHandle::new(&existing);
        }
        let attempt = crate::physical_runtime::durability::mutation::PhysicalMutationAttempt::new(
            &prepared,
            Arc::downgrade(self),
        );
        if let Some(step) = anchored_step {
            attempt.register_publication_step(step);
        }
        state.attempts.insert(identity, Arc::clone(&attempt));
        state.counters.record_started();

        let handle = PhysicalMutationHandle::new(&attempt);
        let weak_owner = Arc::downgrade(self);
        let worker_attempt = Arc::clone(&attempt);
        let prepared_slot = Arc::new(Mutex::new(Some(prepared)));
        let worker_prepared = Arc::clone(&prepared_slot);
        let job: worker_pool::MutationJob = Box::new(move || {
            let prepared = worker_prepared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
                .expect("one worker consumes one exact prepared mutation");
            run_worker(weak_owner, worker_attempt, prepared);
        });
        let job = match self.worker_pool.dispatch(&mut state.workers, job) {
            worker_pool::MutationDispatch::Parked => return handle,
            worker_pool::MutationDispatch::NeedsWorker(job) => job,
        };
        let pool = Arc::clone(&self.worker_pool);
        let exited = Arc::new(AtomicBool::new(false));
        let worker_exit = Arc::clone(&exited);
        let worker = std::thread::Builder::new()
            .name("worth-mutation-worker".to_owned())
            .spawn(move || pool.work(job, worker_exit));
        match worker {
            Ok(worker) => {
                state
                    .workers
                    .push(worker_pool::MutationWorker::new(worker, exited));
            }
            Err(_) => {
                let prepared = prepared_slot
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take()
                    .expect("failed spawn retains the exact prepared mutation");
                drop(state);
                self.settle_without_worker(
                    attempt,
                    prepared,
                    crate::physical_runtime::PhysicalMutationProvenNoEffectCause::WorkerUnavailableBeforeGroupSeal,
                );
            }
        }
        handle
    }

    pub(in crate::physical_runtime) fn stop_and_drain(
        &self,
    ) -> super::PhysicalMutationTerminalState {
        let (attempts, workers) = {
            let mut state = self.state();
            state.accepting = false;
            let attempts = state.attempts.values().cloned().collect::<Vec<_>>();
            let workers = std::mem::take(&mut state.workers);
            self.worker_pool.stop();
            (attempts, workers)
        };
        for attempt in attempts {
            attempt.mark_runtime_closing();
        }
        self.yieldpoint
            .pause(super::PhysicalMutationCheckpoint::RuntimeClosingMarked);
        for worker in workers {
            worker.join();
        }
        let mut state = self.state();
        let shutdown = PhysicalMutationShutdown::from_observation(state.counters.snapshot());
        let completed_unobserved = std::mem::take(&mut state.completed_unobserved);
        let cost = super::PhysicalMutationCostSnapshot {
            groups_formed: state.completed_groups.len() as u64,
            data_writes: state.data_writes,
            data_bytes: state.data_bytes,
            records: state.records,
            acknowledgments: shutdown.completed(),
            peak_group_members: state.peak_group_members,
        };
        super::PhysicalMutationTerminalState::new(shutdown, completed_unobserved, cost)
    }

    pub(in crate::physical_runtime) fn observation(
        &self,
    ) -> crate::physical_runtime::PhysicalMutationObservation {
        self.state().counters.snapshot()
    }

    pub(in crate::physical_runtime) fn record_completed_unobserved(
        &self,
        event: crate::physical_runtime::CompletedUnobservedPhysicalMutation,
    ) {
        let mut state = self.state();
        state.counters.record_completed_unobserved(event);
        state.completed_unobserved.push(event);
    }

    pub(in crate::physical_runtime) fn record_cancellation(
        &self,
        class: crate::physical_runtime::PhysicalMutationCancellationClass,
    ) {
        self.state().counters.record_cancellation(class);
    }

    fn record_terminal(
        &self,
        attempt: &crate::physical_runtime::durability::mutation::PhysicalMutationAttempt,
        terminal: PhysicalMutationTerminalFact,
        panicked: bool,
    ) {
        // The physical fact must survive later binding persistence or delivery failure.
        attempt.install_terminal(terminal.clone());
        let persisted = catch_unwind(AssertUnwindSafe(|| {
            self.director
                .upgrade()
                .ok_or(())?
                .persist_mutation_terminal(&terminal)
                .map_err(|_| ())
        }));
        let settlement_failure = if panicked {
            Some(crate::physical_runtime::AnchoredRecordStepSettlementFailure::ExecutionPanicked)
        } else if !matches!(persisted, Ok(Ok(()))) {
            Some(crate::physical_runtime::AnchoredRecordStepSettlementFailure::TerminalPersistence)
        } else {
            None
        };

        let terminal_class = match &terminal {
            PhysicalMutationTerminalFact::Completed(_) => PhysicalMutationTerminalClass::Completed,
            PhysicalMutationTerminalFact::ProvenNoEffect(_) => {
                PhysicalMutationTerminalClass::ProvenNoEffect
            }
            PhysicalMutationTerminalFact::Indeterminate(_) => {
                PhysicalMutationTerminalClass::Indeterminate
            }
        };
        let completed_cost = match &terminal {
            PhysicalMutationTerminalFact::Completed(fact) => Some((
                fact.group_binding().group_identity(),
                u64::from(fact.breadth().data_effect_count()),
                fact.observation().bytes_completed(),
                fact.persisted_records().len() as u64,
                u64::from(fact.group_binding().member_count().get()),
            )),
            PhysicalMutationTerminalFact::ProvenNoEffect(_)
            | PhysicalMutationTerminalFact::Indeterminate(_) => None,
        };

        let completed_unobserved =
            matches!(terminal_class, PhysicalMutationTerminalClass::Completed)
                .then(|| attempt.record_completed_unobserved_on_completion())
                .flatten();
        let mut state = self.state();
        state.counters.record_terminal(terminal_class, panicked);
        if let Some((group, data_writes, data_bytes, records, group_members)) = completed_cost {
            state.completed_groups.insert(group);
            state.data_writes = state.data_writes.saturating_add(data_writes);
            state.data_bytes = state.data_bytes.saturating_add(data_bytes);
            state.records = state.records.saturating_add(records);
            state.peak_group_members = state.peak_group_members.max(group_members);
        }
        if let Some(event) = completed_unobserved {
            state.counters.record_completed_unobserved(event);
            state.completed_unobserved.push(event);
        }
        drop(state);
        attempt.finish_anchored_step(&terminal, settlement_failure);
        if !panicked {
            self.yieldpoint
                .pause(super::PhysicalMutationCheckpoint::BeforeJournalTerminalVisibility);
        }
        attempt.publish_terminal();
    }

    fn settle_without_worker(
        &self,
        attempt: Arc<crate::physical_runtime::durability::mutation::PhysicalMutationAttempt>,
        prepared: PreparedPhysicalMutation,
        cause: crate::physical_runtime::PhysicalMutationProvenNoEffectCause,
    ) {
        let terminal = self.director.upgrade().map_or_else(
            || {
                PhysicalMutationTerminalFact::Indeterminate(
                    IndeterminatePhysicalMutation::possible_effect(
                        attempt.identity(),
                        attempt.idempotency_identity(),
                        attempt.fingerprint(),
                        PhysicalMutationIndeterminateStage::RuntimeUnavailable,
                        0,
                    ),
                )
            },
            |director| match director.settle_prepared_before_group_seal(prepared, cause) {
                crate::physical_runtime::PhysicalPreSealCancellationOutcome::ProvenNoEffect(
                    terminal,
                ) => PhysicalMutationTerminalFact::ProvenNoEffect(terminal),
                crate::physical_runtime::PhysicalPreSealCancellationOutcome::NotCancelled {
                    ..
                } => PhysicalMutationTerminalFact::Indeterminate(
                    IndeterminatePhysicalMutation::possible_effect(
                        attempt.identity(),
                        attempt.idempotency_identity(),
                        attempt.fingerprint(),
                        PhysicalMutationIndeterminateStage::WalAppend,
                        0,
                    ),
                ),
            },
        );
        self.record_terminal(&attempt, terminal, false);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, PhysicalMutationLifecycleState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Drop for PhysicalMutationRuntimeOwner {
    /// An owner dropped without `stop_and_drain` still releases its parked
    /// workers; a running worker exits after its job, as a detached one did.
    fn drop(&mut self) {
        self.worker_pool.stop();
    }
}
