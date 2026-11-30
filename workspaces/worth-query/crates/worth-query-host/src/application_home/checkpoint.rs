//! Manual capture, recovery and inspection use the Directory's actual owner.
use super::runtime::{DirectoryHome, WorthQueryApplicationHome};
use worth_execution::ExecutionRequest;
use worth_store_application::{
    ApplicationHomeCheckpoint, ApplicationHomeCheckpointDenial,
    ApplicationHomeCheckpointInspection, ApplicationHomeCheckpointLimits,
};

#[derive(Debug)]
pub enum WorthQueryApplicationHomeCheckpointDenial {
    MemoryLifecycleRequired,
    /// The Home's installed execution policy refused the requested funding.
    Execution(worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial),
    CoupledOutputRetention(
        worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenial,
    ),
    Directory(Box<ApplicationHomeCheckpointDenial>),
}

/// The Directory Home's selected checkpoint inspection and settlement entrance.
pub struct WorthQueryHomeCheckpointPort<'home> {
    directory: &'home DirectoryHome,
    limits: ApplicationHomeCheckpointLimits,
}

impl WorthQueryHomeCheckpointPort<'_> {
    pub fn inspect(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<ApplicationHomeCheckpointInspection, ApplicationHomeCheckpointDenial> {
        self.directory.inspect_checkpoint(self.limits, request)
    }

    pub fn settle(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<ApplicationHomeCheckpoint, ApplicationHomeCheckpointDenial> {
        self.directory.recover_checkpoint(request)
    }
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    pub fn checkpoint_port(&self) -> Option<WorthQueryHomeCheckpointPort<'_>> {
        Some(WorthQueryHomeCheckpointPort {
            directory: self.directory.as_deref()?,
            limits: self.checkpoint_limits,
        })
    }

    pub fn checkpoint(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<ApplicationHomeCheckpoint, WorthQueryApplicationHomeCheckpointDenial> {
        let directory = self
            .directory
            .as_ref()
            .ok_or(WorthQueryApplicationHomeCheckpointDenial::MemoryLifecycleRequired)?;
        self.query
            .flush_pending_coupled_outputs(request)
            .map_err(WorthQueryApplicationHomeCheckpointDenial::CoupledOutputRetention)?;
        directory
            .checkpoint(request)
            .map_err(|cause| WorthQueryApplicationHomeCheckpointDenial::Directory(Box::new(cause)))
    }

    pub fn checkpoint_in_advancement(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<ApplicationHomeCheckpoint, WorthQueryApplicationHomeCheckpointDenial> {
        self.checkpoint(&phase.execution_request())
    }

    pub fn recover_checkpoint(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<ApplicationHomeCheckpoint, WorthQueryApplicationHomeCheckpointDenial> {
        self.checkpoint_port()
            .ok_or(WorthQueryApplicationHomeCheckpointDenial::MemoryLifecycleRequired)?
            .settle(request)
            .map_err(|cause| WorthQueryApplicationHomeCheckpointDenial::Directory(Box::new(cause)))
    }

    /// Receiver-owned observation of the actual selected attempt before Native ACK.
    #[doc(hidden)]
    pub fn checkpoint_with_native_ack_observer_for_test(
        &self,
        request: &ExecutionRequest<'_, '_>,
        observer: Box<dyn Fn() + Send + Sync>,
    ) -> Result<ApplicationHomeCheckpoint, WorthQueryApplicationHomeCheckpointDenial> {
        let directory = self
            .directory
            .as_ref()
            .ok_or(WorthQueryApplicationHomeCheckpointDenial::MemoryLifecycleRequired)?;
        self.query
            .flush_pending_coupled_outputs(request)
            .map_err(WorthQueryApplicationHomeCheckpointDenial::CoupledOutputRetention)?;
        directory
            .checkpoint_operation(self.checkpoint_limits)
            .map_err(|cause| WorthQueryApplicationHomeCheckpointDenial::Directory(Box::new(cause)))?
            .checkpoint_with_native_ack_observer_for_test(request, observer)
            .map_err(|cause| WorthQueryApplicationHomeCheckpointDenial::Directory(Box::new(cause)))
    }

    pub fn inspect_checkpoint(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<ApplicationHomeCheckpointInspection, WorthQueryApplicationHomeCheckpointDenial>
    {
        self.checkpoint_port()
            .ok_or(WorthQueryApplicationHomeCheckpointDenial::MemoryLifecycleRequired)?
            .inspect(request)
            .map_err(|cause| WorthQueryApplicationHomeCheckpointDenial::Directory(Box::new(cause)))
    }

    /// D14 sealed certification door: discards every durable `RetentionClass::Derived`
    /// artifact held by this Directory Home so reopen reconstructs from authoritative
    /// journals only. Callers are recorded in `tools/boundary-check/config/control-callers.txt`.
    #[doc(hidden)]
    pub fn discard_derived_for_test(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<u64, WorthQueryApplicationHomeCheckpointDenial> {
        self.directory
            .as_ref()
            .ok_or(WorthQueryApplicationHomeCheckpointDenial::MemoryLifecycleRequired)?
            .discard_derived_for_test(request)
            .map_err(|cause| WorthQueryApplicationHomeCheckpointDenial::Directory(Box::new(cause)))
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryApplicationHomeCheckpointDenial,
    "query.host.checkpoint", "The Home could not create a checkpoint.",
    match {
        Self::MemoryLifecycleRequired => (InvalidInput),
        Self::Execution(cause) => (from cause),
        Self::CoupledOutputRetention(cause) => (from cause),
        Self::Directory(cause) => (from cause.as_ref()),
    }
);
