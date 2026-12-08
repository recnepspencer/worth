//! Anchored-record strategy for member batches followed by a selected anchor.
use super::super::{
    staging::OpenStaging, AnchoredRecordMemberLocator, AnchoredRecordState, AnchoredRecords,
};
use super::step_custody::*;
use super::{AnchoredRecordPublicationFailure, AnchoredRecordPublished};
use crate::physical_runtime::anchored_publication::*;
use std::sync::{Arc, Mutex, Weak};
use worth_execution::{ExecutionInterruptionView, MapKernelStop};

mod admission;
mod anchor_step;
mod failure;
mod progression;
mod recovery;
use admission::{FinalSelection, PublicationPlan};
pub use failure::{AnchoredRecordOperationFailure, AnchoredRecordPublicationFailureCustody};
pub use recovery::{
    AnchoredRecordPublicationRecovery, AnchoredRecordPublicationResume, AnchoredRecordStoppedPoll,
    AnchoredRecordStoppedPublication,
};

#[must_use]
pub struct AnchoredRecordPublicationOperation(pub(super) AnchoredPublicationOp<RecordPublication>);
pub enum AnchoredRecordPublicationStart {
    Ready {
        operation: AnchoredRecordPublicationOperation,
        recovery: AnchoredRecordPublicationRecovery,
    },
    AlreadyPublished(AnchoredRecordPublished),
    Refused(AnchoredRecordOperationFailure),
}
pub enum AnchoredRecordPublicationStep {
    Pending(AnchoredRecordPublicationOperation),
    Ready(AnchoredRecordPublicationOperation),
    Completed(AnchoredRecordPublished),
    Failed(AnchoredRecordPublicationFailureCustody),
}

/// Descriptive facts only. An observation cannot advance or certify a selection.
#[derive(Clone)]
pub struct AnchoredRecordPublicationObservation {
    identity: AnchoredRecordPublicationIdentity,
    prefix: Vec<AnchoredRecordMemberLocator>,
    stopped: bool,
    accepted: Option<crate::physical_runtime::PhysicalMutationIdentity>,
    terminal: Option<AnchoredRecordPublished>,
    step_terminal: Option<Arc<AnchoredRecordStepTerminal>>,
}
impl AnchoredRecordPublicationObservation {
    pub fn identity(&self) -> AnchoredRecordPublicationIdentity {
        self.identity
    }
    pub fn completed_prefix(&self) -> &[AnchoredRecordMemberLocator] {
        &self.prefix
    }
    pub fn stopped(&self) -> bool {
        self.stopped
    }
    pub fn accepted_mutation(&self) -> Option<crate::physical_runtime::PhysicalMutationIdentity> {
        self.accepted
    }
    pub fn terminal(&self) -> Option<&AnchoredRecordPublished> {
        self.terminal.as_ref()
    }
    pub fn step_terminal(&self) -> Option<&Arc<AnchoredRecordStepTerminal>> {
        self.step_terminal.as_ref()
    }
}

pub(in crate::physical_runtime) struct RecordPublication;
pub(in crate::physical_runtime) type PublicationShared = Publication<RecordPublication>;

pub(in crate::physical_runtime) struct RecordProgress {
    final_selection: Option<FinalSelection>,
    prefix: Vec<AnchoredRecordMemberLocator>,
    written_batches: usize,
    pub(super) accepted: Option<Arc<AcceptedStep>>,
    contents: Vec<([u8; 32], u64)>,
    kind: AnchoredRecordStepKind,
    last_terminal: Option<Arc<AnchoredRecordStepTerminal>>,
    terminal: Option<AnchoredRecordPublished>,
    staging_open: Option<OpenStaging>,
}

impl RecordProgress {
    fn new(staging_open: Option<OpenStaging>) -> Self {
        Self {
            final_selection: None,
            prefix: Vec::new(),
            written_batches: 0,
            accepted: None,
            contents: Vec::new(),
            kind: AnchoredRecordStepKind::Members { batch_index: 0 },
            last_terminal: None,
            terminal: None,
            staging_open,
        }
    }
}

type OpFailure = AnchoredRecordOperationFailure;

impl AnchoredPublicationKind for RecordPublication {
    type Identity = AnchoredRecordPublicationIdentity;
    type Owner = AnchoredRecordState;
    type Plan = PublicationPlan;
    type Progress = RecordProgress;
    type Retired = Option<FinalSelection>;
    type Receiver<'a> = AnchoredRecords<'a>;
    type Context<'a> = Option<&'a dyn AnchoredRecordStepCustodyPort>;
    type Completion = AnchoredRecordPublished;
    type Failure = OpFailure;

    const POLL_AFTER_SUBMIT: bool = false;
    const PENDING_WHEN_STOPPED: bool = false;

    fn require_receiver(
        shared: &PublicationShared,
        records: &AnchoredRecords<'_>,
    ) -> Result<(), OpFailure> {
        let owner = records.runtime.anchored_publication_owner();
        if shared.identity.runtime != records.runtime.runtime_identity()
            || !Weak::ptr_eq(&shared.owner, &Arc::downgrade(&owner))
        {
            return Err(OpFailure::ForeignReceiver);
        }
        let state = owner.lock().unwrap_or_else(|p| p.into_inner());
        if state
            .active
            .as_ref()
            .is_some_and(|active| std::ptr::eq(active.as_ptr(), shared))
        {
            Ok(())
        } else {
            Err(OpFailure::PublicationOwnerReleased)
        }
    }

    fn has_accepted(progress: &RecordProgress) -> bool {
        progress.accepted.is_some()
    }

    fn submit(
        shared: &Arc<PublicationShared>,
        records: &AnchoredRecords<'_>,
        port: Option<&dyn AnchoredRecordStepCustodyPort>,
        plan: PublicationPlan,
        interruption: Option<Arc<ExecutionInterruptionView>>,
    ) -> Result<(), OpFailure> {
        progression::submit_next(shared, records, port, plan, interruption)
    }

    fn poll(
        shared: &PublicationShared,
        records: &AnchoredRecords<'_>,
    ) -> Result<Settlement, OpFailure> {
        progression::settle_accepted(shared, records)
    }

    fn completion(
        shared: &PublicationShared,
        _: Settlement,
    ) -> Result<Option<AnchoredRecordPublished>, OpFailure> {
        Ok(shared.state().progress.terminal.clone())
    }

    fn retire_on_stop(state: &mut State<Self>) -> Self::Retired {
        let progress = &mut state.progress;
        let anchor_in_flight = progress.kind == AnchoredRecordStepKind::Anchor
            && (state.preparing || progress.accepted.is_some());
        if anchor_in_flight {
            None
        } else {
            progress.final_selection.take()
        }
    }

    fn retire(shared: &PublicationShared) {
        progression::retire(shared.state());
    }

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

impl PublicationShared {
    pub(super) fn observe(&self) -> AnchoredRecordPublicationObservation {
        let state = self.state();
        let progress = &state.progress;
        AnchoredRecordPublicationObservation {
            identity: self.identity,
            prefix: progress.prefix.clone(),
            stopped: state.stopped,
            accepted: progress
                .accepted
                .as_ref()
                .map(|step| step.mutation_identity()),
            terminal: progress.terminal.clone(),
            step_terminal: progress
                .accepted
                .as_ref()
                .and_then(|step| step.observed_terminal())
                .or_else(|| progress.last_terminal.clone()),
        }
    }
}

impl AnchoredRecordPublicationOperation {
    pub(in crate::physical_runtime::anchored_records) fn wait(&self) {
        let accepted = self.0.publication.state().progress.accepted.clone();
        if let Some(step) = accepted {
            step.wait();
        }
    }

    /// Owned inspection snapshot; cloning the completed prefix costs O(members).
    pub fn observe(&self) -> AnchoredRecordPublicationObservation {
        self.0.publication.observe()
    }

    /// Permanently removes advancement; it does not roll back an accepted step.
    pub fn stop(self) -> AnchoredRecordStoppedPublication {
        AnchoredRecordStoppedPublication(self.0.stop())
    }

    pub fn step(
        self,
        records: &AnchoredRecords<'_>,
        custody: &dyn AnchoredRecordStepCustodyPort,
    ) -> AnchoredRecordPublicationStep {
        self.drive(records, Some(custody))
    }

    pub(in crate::physical_runtime::anchored_records) fn drive(
        self,
        records: &AnchoredRecords<'_>,
        custody: Option<&dyn AnchoredRecordStepCustodyPort>,
    ) -> AnchoredRecordPublicationStep {
        use AnchoredRecordPublicationStep as Outcome;
        match self.0.step(records, custody) {
            Step::Pending(operation) => Outcome::Pending(Self(operation)),
            Step::Ready(operation) => Outcome::Ready(Self(operation)),
            Step::Completed(receipt) => Outcome::Completed(receipt),
            Step::Failed(stopped, cause) => {
                Outcome::Failed(AnchoredRecordPublicationFailureCustody {
                    stopped: AnchoredRecordStoppedPublication(stopped),
                    cause,
                })
            }
        }
    }
}
