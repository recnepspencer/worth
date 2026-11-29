mod home_owner;
mod home_owner_progress;
pub use home_owner::{
    RetiredRuntimeWorldHome, RuntimeWorldHomeRetirement, RuntimeWorldHomeRetirementDenial,
    RuntimeWorldHomeRetirementProgress,
};
mod admission;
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

pub use report::{RuntimeWorldCloseReport, RuntimeWorldRecoveredCustodyReport};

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
