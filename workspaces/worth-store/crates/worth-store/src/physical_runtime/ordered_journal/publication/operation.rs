//! Journal-specific correlation and publication of a single tail successor.
use super::{outcome::*, recovery::*, *};
use crate::physical_runtime::anchored_publication::*;
use crate::physical_runtime::{
    record_serving::PreparedDurableRecordAppend, AnchoredRecordStepSettlementFailure,
    PhysicalMutationAttempt, PhysicalMutationTerminalFact,
};
use std::sync::{Arc, Weak};
use worth_execution::{ExecutionInterruptionView, ExecutionMemoryReservation, MapKernelStop};

type OpFailure = OrderedJournalOperationFailure;

#[must_use]
pub struct OrderedJournalPublicationOperation(pub(super) AnchoredPublicationOp<JournalPublication>);
pub enum OrderedJournalPublicationStart {
    Ready {
        operation: OrderedJournalPublicationOperation,
        recovery: OrderedJournalPublicationRecovery,
    },
    AlreadyCommitted(OrderedJournalCommitted),
    Refused(OrderedJournalOperationFailure),
}
pub enum OrderedJournalPublicationStep {
    Pending(OrderedJournalPublicationOperation),
    Completed(OrderedJournalCommitted),
    Failed(OrderedJournalPublicationFailureCustody),
}

pub(in crate::physical_runtime) struct JournalPublication;
pub(in crate::physical_runtime) type JournalPublicationShared = Publication<JournalPublication>;

pub(in crate::physical_runtime) struct JournalProgress {
    pub(super) input: Option<ExecutionMemoryReservation>,
    pub(super) accepted: Option<AcceptedMutation<OrderedJournalPublicationTerminal>>,
    pub(super) unresolved_duplicate: bool,
}

impl JournalProgress {
    pub(super) fn new(input: Option<ExecutionMemoryReservation>) -> Self {
        Self {
            input,
            accepted: None,
            unresolved_duplicate: false,
        }
    }
}

impl AnchoredPublicationKind for JournalPublication {
    type Identity = OrderedJournalPublicationSource;
    type Owner = OrderedJournalState;
    type Plan = AnchoredRecordAppend;
    type Progress = JournalProgress;
    type Retired = Option<ExecutionMemoryReservation>;
    type Receiver<'a> = OrderedJournal<'a>;
    type Context<'a> = ();
    type Completion = OrderedJournalCommitted;
    type Failure = OpFailure;

    const POLL_AFTER_SUBMIT: bool = true;
    const PENDING_WHEN_STOPPED: bool = true;

    fn require_receiver(
        shared: &JournalPublicationShared,
        journal: &OrderedJournal<'_>,
    ) -> Result<(), OpFailure> {
        let owner = journal.runtime.ordered_journal_owner();
        if journal.name != shared.identity.journal
            || journal.runtime.runtime_identity() != shared.identity.runtime
            || !Weak::ptr_eq(&shared.owner, &Arc::downgrade(&owner))
        {
            return Err(OpFailure::ForeignReceiver);
        }
        let inert = {
            let state = shared.state();
            state.progress.recorded_or_visible()
                || (state.stopped && state.progress.accepted.is_none() && !state.preparing)
        };
        if inert
            || owner
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .active
                .as_ref()
                .is_some_and(|active| std::ptr::eq(active.as_ptr(), shared))
        {
            Ok(())
        } else {
            Err(OpFailure::OwnerReleased)
        }
    }

    fn has_accepted(progress: &JournalProgress) -> bool {
        progress.accepted.is_some()
    }

    fn submit(
        shared: &Arc<JournalPublicationShared>,
        journal: &OrderedJournal<'_>,
        (): (),
        plan: AnchoredRecordAppend,
        interruption: Option<Arc<ExecutionInterruptionView>>,
    ) -> Result<(), OpFailure> {
        let prepared = plan
            .into_durable_append()
            .map_err(journal_failure)?
            .prepare_with_interruption(&journal.runtime.record_submission(), interruption)
            .map_err(journal_failure)?;
        let stopped = {
            let mut state = shared.state();
            state.progress.accepted = Some(AcceptedMutation::new(prepared_identity(&prepared)));
            state.stopped
        };
        match prepared {
            PreparedDurableRecordAppend::Prepared(prepared)
                if prepared.disposition() == crate::physical_runtime::PhysicalMutationAdmissionDisposition::DuplicateUnresolved =>
            {
                shared.retain_unstarted(prepared, None);
                return Err(OpFailure::UnresolvedDuplicate);
            }
            prepared if stopped => match cancel_unstarted(journal.runtime, prepared) {
                UnstartedCancellation::Terminal(fact) => shared.finish_visible(&fact),
                UnstartedCancellation::Refused { prepared, cause } => {
                    shared.retain_unstarted(prepared, Some(cause));
                    return Err(OpFailure::Settlement(AnchoredRecordStepSettlementFailure::UnstartedCancellationRefused(cause)));
                }
            },
            PreparedDurableRecordAppend::Prepared(prepared) => {
                prepared.start_ordered_journal(shared.clone());
            }
            PreparedDurableRecordAppend::Terminal(fact) => shared.finish_visible(&fact),
        }
        Ok(())
    }

    fn poll(
        shared: &JournalPublicationShared,
        _: &OrderedJournal<'_>,
    ) -> Result<Settlement, OpFailure> {
        shared.poll_terminal()
    }

    fn completion(
        shared: &JournalPublicationShared,
        settlement: Settlement,
    ) -> Result<Option<OrderedJournalCommitted>, OpFailure> {
        match settlement {
            Settlement::Pending => Ok(None),
            Settlement::Settled => shared
                .readmit_committed()
                .map(Some)
                .ok_or(OpFailure::CompletionReadmissionMismatch),
        }
    }

    fn retire_on_stop(state: &mut State<Self>) -> Self::Retired {
        if state.progress.accepted.is_none() && !state.preparing {
            state.live = false;
            state.progress.input.take()
        } else {
            None
        }
    }

    fn retire(_: &JournalPublicationShared) {}
    fn stopped() -> OpFailure {
        OpFailure::Stopped
    }
    fn panicked() -> OpFailure {
        OpFailure::Panicked
    }
    fn request_stopped(cause: MapKernelStop) -> OpFailure {
        OpFailure::OriginalRequestStopped(cause)
    }
}

impl JournalPublicationShared {
    pub(super) fn observe(&self) -> OrderedJournalPublicationObservation {
        self.observe_existing();
        let state = self.state();
        OrderedJournalPublicationObservation {
            source: self.identity,
            mutation: state.progress.accepted.as_ref().map(|step| step.identity),
            stopped: state.stopped,
            terminal: state.progress.visible_terminal(),
        }
    }

    pub(in crate::physical_runtime) fn bind(&self, attempt: &Arc<PhysicalMutationAttempt>) {
        self.state()
            .progress
            .accepted
            .as_mut()
            .expect("journal mutation accepted")
            .bind(attempt);
    }

    pub(in crate::physical_runtime) fn preserve_fact(&self, fact: &PhysicalMutationTerminalFact) {
        self.state()
            .progress
            .accepted
            .as_mut()
            .expect("journal mutation accepted")
            .fact = Some(fact.clone());
    }
}

impl OrderedJournalPublicationOperation {
    /// The submitted original has a live worker and no visible terminal yet.
    pub fn worker_is_pending(&self) -> bool {
        let state = self.0.publication.state();
        !state.stopped
            && state.live
            && state
                .progress
                .accepted
                .as_ref()
                .is_some_and(AcceptedMutation::has_worker)
    }

    /// Stopped, refused, and lost-worker originals still need `step`.
    pub fn awaiting_worker(&self) -> bool {
        let state = self.0.publication.state();
        state.live
            && !state.stopped
            && !state.progress.unresolved_duplicate
            && state
                .progress
                .accepted
                .as_ref()
                .is_some_and(|step| step.refusal.is_none() && step.has_worker())
    }

    pub fn observe(&self) -> OrderedJournalPublicationObservation {
        self.0.publication.observe()
    }

    pub fn stop(self) -> OrderedJournalStoppedPublication {
        OrderedJournalStoppedPublication(self.0.stop())
    }

    pub fn step(self, journal: &OrderedJournal<'_>) -> OrderedJournalPublicationStep {
        match self.0.step(journal, ()) {
            Step::Pending(operation) => OrderedJournalPublicationStep::Pending(Self(operation)),
            Step::Completed(committed) => OrderedJournalPublicationStep::Completed(committed),
            Step::Failed(stopped, cause) => {
                OrderedJournalPublicationStep::Failed(OrderedJournalPublicationFailureCustody {
                    stopped: OrderedJournalStoppedPublication(stopped),
                    cause,
                })
            }
            Step::Ready(_) => unreachable!("a journal has one publication step"),
        }
    }
}

impl std::fmt::Debug for OrderedJournalPublicationOperation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("OrderedJournalPublicationOperation")
            .field(&self.observe())
            .finish()
    }
}
