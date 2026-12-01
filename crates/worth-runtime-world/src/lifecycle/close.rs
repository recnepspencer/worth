mod home_owner;
mod home_owner_progress;
pub use home_owner::{
    RetiredRuntimeWorldHome, RuntimeWorldHomeRetirement, RuntimeWorldHomeRetirementDenial,
    RuntimeWorldHomeRetirementProgress,
};
mod admission;
mod component_custody;
#[path = "close/drain.rs"]
mod drain;
#[path = "close/history_reclamation.rs"]
pub(super) mod history_reclamation;
pub(crate) use admission::{checkpoint as checkpoint_close_step, RecoveredCloseReceipt};
mod recovered;
mod recovered_native;
#[path = "close/report.rs"]
mod report;
mod result_snapshots;
pub(in crate::lifecycle) use recovered::retire as retire_recovered;
pub use result_snapshots::{
    RuntimeWorldResultSnapshotCleanup, RuntimeWorldResultSnapshotCleanupDenial,
    RuntimeWorldResultSnapshotCleanupProgress,
};

pub use report::{
    RuntimeWorldCloseReport, RuntimeWorldRecoveredCustodyReport, RuntimeWorldRetainedRecordReport,
};

/// Internal close progression for a managed Runtime World owner. The state
/// is explicit so close cannot be represented by a boolean with no transition
/// semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuntimeWorldCloseState {
    Open,
    Closing,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeWorldCloseDenial {
    CloseNotCompleted,
    OwnerUnavailable,
    Busy,
    Stopped(worth_execution::MapKernelStop),
    Execution(worth_execution::WorkCeilingDenial),
    PublicationFrontierChanged,
    UnresolvedBusinessCustody,
    CleanupRequired,
    DurableCreationPending {
        attempt: worth_foundational::facade::DurableCompositePublicationAttemptIdentity,
        destination: worth_foundational::facade::DurableProductBranchIncarnation,
    },
    CloseProgressPoisoned,
    CloseProgressInvariant,
    RecoveredNativeRetirement(
        worth_relational::facade::change_source::RelationalRetainedObservationRetirementDenial,
    ),
    ReportAllocationFailed,
    UndeliveredPublication,
    AlreadyClosing,
    AlreadyClosed,
    /// A declared in-flight critical section could not be drained.
    InFlightCriticalSection,
    /// The Home retains an actual accepted journal job that can still settle.
    DurablePublicationUnsettled,
}

use super::owner::RuntimeWorldOwnerRoot;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Close under the caller's original request. Busy or stopped admission
    /// leaves Open; after sealing, the SAME retained task resumes in Closing.
    /// Unresolved live business custody refuses before sealing. Unclaimed
    /// recovered durable obligations remain journal-backed and are reported.
    /// Head retirement
    /// runs outside admission locks and retains each exact item on refusal.
    pub fn close(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RuntimeWorldCloseReport, RuntimeWorldCloseDenial> {
        drain::close_owner(&self.state, request)
    }

    pub fn lifecycle_observation(&self) -> super::RuntimeWorldOwnerLifecycleObservation {
        match self
            .state
            .close
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .state()
        {
            RuntimeWorldCloseState::Open => super::RuntimeWorldOwnerLifecycleObservation::Open,
            RuntimeWorldCloseState::Closing => {
                super::RuntimeWorldOwnerLifecycleObservation::Closing
            }
            RuntimeWorldCloseState::Closed => super::RuntimeWorldOwnerLifecycleObservation::Closed,
        }
    }
}

impl<D, I, E, Ctx, T> super::ports::RuntimeWorldLifecycleService
    for RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn bootstrap_root(
        &self,
        intent: crate::branch::RuntimeWorldBootstrapIntent,
    ) -> crate::branch::RuntimeWorldBootstrapOutcome {
        RuntimeWorldOwnerRoot::bootstrap_root(self, intent)
    }

    fn close(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RuntimeWorldCloseReport, RuntimeWorldCloseDenial> {
        RuntimeWorldOwnerRoot::close(self, request)
    }
}

#[derive(Debug)]
pub(crate) struct RuntimeWorldCloseContract {
    state: RuntimeWorldCloseState,
    progress: Option<std::sync::Arc<std::sync::Mutex<drain::CloseProgress>>>,
}

impl RuntimeWorldCloseContract {
    pub(super) fn retirement_task(
        &self,
    ) -> Result<std::sync::Arc<std::sync::Mutex<drain::CloseProgress>>, RuntimeWorldCloseDenial>
    {
        match self.state {
            RuntimeWorldCloseState::Open | RuntimeWorldCloseState::Closing => {
                Err(RuntimeWorldCloseDenial::CloseNotCompleted)
            }
            RuntimeWorldCloseState::Closed => self
                .progress
                .as_ref()
                .cloned()
                .ok_or(RuntimeWorldCloseDenial::CloseProgressInvariant),
        }
    }
    pub(crate) const fn open() -> Self {
        Self {
            state: RuntimeWorldCloseState::Open,
            progress: None,
        }
    }

    pub(crate) const fn state(&self) -> RuntimeWorldCloseState {
        self.state
    }

    fn begin_admitted(&mut self, task: std::sync::Arc<std::sync::Mutex<drain::CloseProgress>>) {
        // The private constructor retains the Open close guard until here.
        self.state = RuntimeWorldCloseState::Closing;
        self.progress = Some(task);
    }

    pub(crate) fn finish(&mut self) -> Result<(), RuntimeWorldCloseDenial> {
        match self.state {
            RuntimeWorldCloseState::Closing => {
                self.state = RuntimeWorldCloseState::Closed;
                Ok(())
            }
            RuntimeWorldCloseState::Open => Err(RuntimeWorldCloseDenial::AlreadyClosing),
            RuntimeWorldCloseState::Closed => Err(RuntimeWorldCloseDenial::AlreadyClosed),
        }
    }
}

use worth_execution::report::Disposition::{Escalate, Final, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};

use worth_relational::facade::change_source::RelationalRetainedObservationRetirementDenial;

crate::denial_report::world_denial_report!(RuntimeWorldCloseDenial, "close", {
    Self::CloseNotCompleted => (
        "close_not_completed",
        "The World close has not completed.",
        (Conflict, Final)
    ),
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World owner is unavailable for close.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::Busy => (
        "busy",
        "Another operation holds World close progress.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::Stopped(cause) => (
        "stopped",
        "Execution stopped World close.",
        (with crate::denial_report::kernel_stop_posture(*cause)); cause
    ),
    Self::Execution(cause) => ("execution", "The execution request refused World close.", (from cause)),
    Self::PublicationFrontierChanged => (
        "publication_frontier_changed",
        "The World publication frontier changed during close.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::UnresolvedBusinessCustody => (
        "unresolved_business_custody",
        "Resolve the outstanding World business custody before closing.",
        (Indeterminate, Escalate)
    ),
    Self::CleanupRequired => (
        "cleanup_required",
        "World cleanup must finish before close can complete.",
        (Conflict, Final)
    ),
    Self::DurableCreationPending { .. } => (
        "durable_creation_pending",
        "The pending durable World branch creation must be settled before close.",
        (Indeterminate, Escalate)
    ),
    Self::CloseProgressPoisoned => (
        "close_progress_poisoned",
        "World close progress is poisoned.",
        (Defect, Escalate)
    ),
    Self::CloseProgressInvariant => (
        "close_progress_invariant",
        "World close progress failed its invariant.",
        (Defect, Escalate)
    ),
    Self::RecoveredNativeRetirement(RelationalRetainedObservationRetirementDenial::OwnerUnavailable) => (
        "recovered_native_retirement",
        "Relational refused retirement of the recovered observation.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::RecoveredNativeRetirement(RelationalRetainedObservationRetirementDenial::RegistrationMismatch | RelationalRetainedObservationRetirementDenial::AccountingMismatch) => (
        "recovered_native_retirement",
        "Relational refused retirement of the recovered observation.",
        (Invariant, Escalate)
    ),
    Self::ReportAllocationFailed => (
        "report_allocation_failed",
        "The World could not allocate the close report.",
        (Exhausted, Final)
    ),
    Self::UndeliveredPublication => (
        "undelivered_publication",
        "Deliver the outstanding World publication before close.",
        (Conflict, Final)
    ),
    Self::AlreadyClosing => (
        "already_closing",
        "World close is already in progress.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::AlreadyClosed => ("already_closed", "The World is already closed.", (Conflict, Final)),
    Self::InFlightCriticalSection => (
        "in_flight_critical_section",
        "A declared World critical section is still in flight.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::DurablePublicationUnsettled => (
        "durable_publication_unsettled",
        "The accepted World publication must settle before close.",
        (Conflict, Retry(AfterBackoff))
    ),
});
