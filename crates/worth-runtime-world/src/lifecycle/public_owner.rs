mod presence;
use super::builder::{MissingRuntimeWorldInput, RuntimeWorldOwnerBuilder};
use super::service_ports::{
    RuntimeWorldBranchPort, RuntimeWorldLifecyclePort, RuntimeWorldObservationPort,
    RuntimeWorldPublicationPort, RuntimeWorldRecoveryPort,
};
use super::{RuntimeWorldOwnerInputs, RuntimeWorldOwnerRoot};
use crate::identity::{RuntimeWorldIdentityExhaustion, RuntimeWorldOwnerIdentity};
use std::sync::Arc;

/// Sole strong World owner. Ports borrow its lifetime through weak references.
/// Dropping it stops admission; already admitted custody remains accountable.
pub struct RuntimeWorldOwner<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    // Presence relinquishes admission before the ordinary Root field is dropped.
    pub(super) presence: presence::PublicWorldPresence,
    pub(super) root: super::owner_backing::StrongWorldOwner<RuntimeWorldOwnerRoot<D, I, E, Ctx, T>>,
}
impl RuntimeWorldOwner<(), (), (), (), ()> {
    pub fn builder() -> RuntimeWorldOwnerBuilder<
        MissingRuntimeWorldInput,
        MissingRuntimeWorldInput,
        MissingRuntimeWorldInput,
        MissingRuntimeWorldInput,
        MissingRuntimeWorldInput,
        MissingRuntimeWorldInput,
    > {
        RuntimeWorldOwnerBuilder::new()
    }
}
impl<D, I, E, Ctx, T> RuntimeWorldOwner<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(in crate::lifecycle) fn from_root(root: RuntimeWorldOwnerRoot<D, I, E, Ctx, T>) -> Self {
        let root = Arc::new(root);
        let presence = presence::PublicWorldPresence::new(&root);
        Self {
            presence,
            root: super::owner_backing::StrongWorldOwner::from_arc(root),
        }
    }

    /// Initialize constant-size cleanup custody after this actual owner sealed.
    pub fn result_snapshot_cleanup_after_close(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        super::RuntimeWorldResultSnapshotCleanup,
        super::RuntimeWorldResultSnapshotCleanupDenial,
    > {
        use super::RuntimeWorldResultSnapshotCleanupDenial as Denial;
        request.consult().map_err(Denial::Stopped)?;
        let state = &self.root.state;
        let operation = state.operation.state.try_lock().map_err(|_| Denial::Busy)?;
        let close = state.close.try_lock().map_err(|_| Denial::Busy)?;
        if !self.root.owner_is_present() {
            return Err(Denial::OwnerUnavailable);
        }
        if close.state() != super::close::RuntimeWorldCloseState::Closed {
            return Err(Denial::CloseNotCompleted);
        }
        if operation.active != 0
            || operation.recovery_active != 0
            || state
                .custody
                .try_unresolved_closed_custody(state.durable.is_some())
                .map_err(|_| Denial::Busy)?
        {
            return Err(Denial::InconsistentSealedCatalog);
        }
        state
            .recovery
            .try_close_recovered_count(state.durable.is_some(), request)
            .map_err(|cause| match cause {
                super::RuntimeWorldCloseDenial::Busy => Denial::Busy,
                super::RuntimeWorldCloseDenial::Stopped(cause) => {
                    Denial::Stopped(worth_execution::WorkCeilingDenial::Stopped(cause))
                }
                super::RuntimeWorldCloseDenial::Execution(cause) => Denial::Stopped(cause),
                super::RuntimeWorldCloseDenial::CloseNotCompleted
                | super::RuntimeWorldCloseDenial::OwnerUnavailable
                | super::RuntimeWorldCloseDenial::PublicationFrontierChanged
                | super::RuntimeWorldCloseDenial::UnresolvedBusinessCustody
                | super::RuntimeWorldCloseDenial::CleanupRequired
                | super::RuntimeWorldCloseDenial::DurableCreationPending { .. }
                | super::RuntimeWorldCloseDenial::RecoveredNativeRetirement(_)
                | super::RuntimeWorldCloseDenial::CloseProgressPoisoned
                | super::RuntimeWorldCloseDenial::CloseProgressInvariant
                | super::RuntimeWorldCloseDenial::ReportAllocationFailed
                | super::RuntimeWorldCloseDenial::UndeliveredPublication
                | super::RuntimeWorldCloseDenial::AlreadyClosing
                | super::RuntimeWorldCloseDenial::AlreadyClosed
                | super::RuntimeWorldCloseDenial::InFlightCriticalSection
                | super::RuntimeWorldCloseDenial::DurablePublicationUnsettled => {
                    Denial::InconsistentSealedCatalog
                }
            })?;
        let frontier = state.history.try_result_snapshot_cleanup_frontier()?;
        Ok(super::RuntimeWorldResultSnapshotCleanup::from_closed_owner(
            state.relational_services().basis_port(),
            state.history.clone(),
            frontier,
        ))
    }

    pub fn admit_managed_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeSealedRuntimeAssembly,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &crate::branch::ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        super::owner::RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        self.root.admit_managed_owned_async_request(
            &bridge.conditional_execution_view(),
            declaration,
            observation,
            relational_source,
            &[],
        )
    }

    pub fn advance_owned_async_source_clock(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeSealedRuntimeAssembly,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &crate::branch::ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
        coordinate: u64,
    ) -> Result<
        worth_signal::facade::TemporalClockAdvanceSummary,
        super::owner::RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        self.root.advance_owned_async_source_clock(
            &bridge.conditional_execution_view(),
            declaration,
            observation,
            relational_source,
            coordinate,
        )
    }

    pub fn admit_unqueued_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeSealedRuntimeAssembly,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &crate::branch::ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        super::owner::RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        self.root.admit_unqueued_owned_async_request(
            &bridge.conditional_execution_view(),
            declaration,
            observation,
            relational_source,
        )
    }

    /// Uses an observed branch-head snapshot, without asserting a committed source.
    pub fn admit_unqueued_owned_async_request_at_branch_head(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeSealedRuntimeAssembly,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &crate::branch::ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        super::owner::RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        self.root.admit_unqueued_owned_async_request_at_branch_head(
            &bridge.conditional_execution_view(),
            declaration,
            observation,
            relational_source,
        )
    }

    pub fn revalidate_managed_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeSealedRuntimeAssembly,
        request: &mut worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        observation: &crate::branch::ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRevalidation,
        super::owner::RuntimeWorldOwnedAsyncManagedRevalidationDenial,
    > {
        self.root.revalidate_managed_owned_async_request(
            &bridge.conditional_execution_view(),
            request,
            observation,
            relational_source,
        )
    }

    pub(super) fn from_inputs(
        inputs: RuntimeWorldOwnerInputs<D, I, E, Ctx, T>,
    ) -> Result<Self, RuntimeWorldIdentityExhaustion> {
        Ok(Self::from_root(RuntimeWorldOwnerRoot::new(inputs)?))
    }
    pub fn owner_identity(&self) -> RuntimeWorldOwnerIdentity {
        self.root.owner_identity()
    }
    pub fn lifecycle_observation(&self) -> super::RuntimeWorldOwnerLifecycleObservation {
        self.root.lifecycle_observation()
    }

    /// Borrow the authority installed by the host for request lease admission.
    pub fn execution_authority(&self) -> Option<&worth_execution::ExecutionAuthority> {
        match self.execution_placement() {
            super::RuntimeWorldExecutionPlacement::Leased { authority, .. } => Some(authority),
            super::RuntimeWorldExecutionPlacement::Serial(_) => None,
        }
    }

    /// How this World's requests run: leased under the host's policy, within
    /// the policy on the calling thread.
    pub fn execution_placement(&self) -> super::RuntimeWorldExecutionPlacement<'_> {
        self.root.state.execution.placement()
    }

    pub fn publication_port(&self) -> RuntimeWorldPublicationPort<D, I, E, Ctx, T> {
        RuntimeWorldPublicationPort::new(self.root.downgrade())
    }
    pub fn observation_port(&self) -> RuntimeWorldObservationPort {
        let service: Arc<dyn super::ports::RuntimeWorldObservationService + Send + Sync> =
            self.root.to_arc();
        RuntimeWorldObservationPort::new(Arc::downgrade(&service))
    }
    pub fn branch_port(&self) -> RuntimeWorldBranchPort {
        let service: Arc<dyn super::ports::RuntimeWorldBranchService + Send + Sync> =
            self.root.to_arc();
        RuntimeWorldBranchPort::new(Arc::downgrade(&service))
    }
    pub fn lifecycle_port(&self) -> RuntimeWorldLifecyclePort {
        let service: Arc<dyn super::ports::RuntimeWorldLifecycleService + Send + Sync> =
            self.root.to_arc();
        RuntimeWorldLifecyclePort::new(Arc::downgrade(&service))
    }

    pub fn history_custody_port(&self) -> super::RuntimeWorldHistoryCustodyPort {
        super::RuntimeWorldHistoryCustodyPort::from_service(self.root.to_arc())
    }

    pub fn inspection_port(&self) -> super::RuntimeWorldInspectionPort {
        let service: Arc<dyn crate::inspection::RuntimeWorldInspectionService + Send + Sync> =
            self.root.to_arc();
        super::RuntimeWorldInspectionPort::new(Arc::downgrade(&service))
    }
    pub fn recovery_port(&self) -> RuntimeWorldRecoveryPort {
        let service: Arc<dyn super::ports::RuntimeWorldRecoveryService + Send + Sync> =
            self.root.to_arc();
        RuntimeWorldRecoveryPort::new(Arc::downgrade(&service))
    }
    /// Clone only a weak reference to the actual attached durable binding.
    /// Capture remains available for stopped-but-owned close settlement.
    pub fn checkpoint_port(&self) -> Option<crate::durability::WorldCheckpointPort> {
        self.root
            .state
            .durable
            .as_ref()
            .map(crate::durability::WorldCheckpointPort::new)
    }
}
