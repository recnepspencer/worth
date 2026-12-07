use std::sync::Arc;
use std::sync::Mutex;
mod attachment;
mod home_retirement;
pub use home_retirement::RetiringRelationalSource;

use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_bridge::facade::RelationalBridgeBranchHeadLease;
use worth_runtime_bridge::facade::RelationalBridgeCanonicalSubscription;
use worth_runtime_bridge::facade::RelationalBridgeSourceConfigurationError;
use worth_runtime_bridge::facade::RuntimeBridgeRelationalSource;

#[derive(Debug)]
pub enum WorthQueryRelationalSourceInstallationDenial {
    BridgeConfiguration(RelationalBridgeSourceConfigurationError),
    CompanionRegistration(worth_relational::facade::mvcc::PublicationCompanionRegistrationStop),
}

/// Shared custody of one installed Relational owner and its exact Bridge registry.
///
/// This integration surface accepts the backend's existing runtime. It neither
/// creates an application schema nor derives source authority from an identity string.
#[doc(hidden)]
#[derive(Clone)]
pub struct WorthQueryRelationalSourceOwner {
    runtime: worth_relational::facade::change_source::RelationalRuntimeHandle,
    pub(crate) runtime_instance_id: u64,
    pub(super) source: RuntimeBridgeRelationalSource,
    pub(super) bridge_head: Arc<Mutex<Option<RelationalBridgeBranchHeadLease>>>,
    pub(crate) invalidation_owner: Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
    canonical_subscription: CanonicalSubscription,
}

#[derive(Clone)]
enum CanonicalSubscription {
    Installed(RelationalBridgeCanonicalSubscription),
    Transition(Arc<StagedCanonicalSubscription>),
}

struct StagedCanonicalSubscription {
    schema: worth_foundational::facade::HomeProgramTransitionSchemaDigest,
    catalog: worth_foundational::facade::HomeProgramTransitionCatalogDigest,
    installed: std::sync::OnceLock<RelationalBridgeCanonicalSubscription>,
}

impl CanonicalSubscription {
    fn get(&self) -> Option<&RelationalBridgeCanonicalSubscription> {
        match self {
            Self::Installed(subscription) => Some(subscription),
            Self::Transition(slot) => slot.installed.get(),
        }
    }
}

impl WorthQueryRelationalSourceOwner {
    pub(crate) fn with_invalidation_owner(
        runtime: RelationalRuntime,
        graph_role: impl Into<Arc<str>>,
        invalidation_owner: Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
    ) -> Result<Self, WorthQueryRelationalSourceInstallationDenial> {
        let runtime_instance_id = runtime.main_branch_identity().runtime_instance_id();
        let runtime = Arc::new(runtime);
        let source =
            RuntimeBridgeRelationalSource::for_graph_role(Arc::clone(&runtime), graph_role)
                .map_err(WorthQueryRelationalSourceInstallationDenial::BridgeConfiguration)?;
        let runtime =
            worth_relational::facade::change_source::RelationalRuntimeHandle::immutable(runtime);
        Self::from_registered_handle(runtime, source, runtime_instance_id, invalidation_owner)
    }

    fn from_registered_handle(
        runtime: worth_relational::facade::change_source::RelationalRuntimeHandle,
        source: RuntimeBridgeRelationalSource,
        runtime_instance_id: u64,
        invalidation_owner: Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
    ) -> Result<Self, WorthQueryRelationalSourceInstallationDenial> {
        let canonical_subscription = CanonicalSubscription::Installed(Self::register_companion(
            &source,
            &invalidation_owner,
        )?);
        Ok(Self::from_source_parts(
            runtime,
            source,
            runtime_instance_id,
            invalidation_owner,
            canonical_subscription,
        ))
    }

    fn register_companion(
        source: &RuntimeBridgeRelationalSource,
        invalidation: &Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
    ) -> Result<RelationalBridgeCanonicalSubscription, WorthQueryRelationalSourceInstallationDenial>
    {
        source
            .begin_canonical_envelope_subscription()
            .and_then(|pending| {
                pending.activate(Arc::clone(invalidation).as_publication_companion())
            })
            .map_err(WorthQueryRelationalSourceInstallationDenial::CompanionRegistration)
    }

    fn from_source_parts(
        runtime: worth_relational::facade::change_source::RelationalRuntimeHandle,
        source: RuntimeBridgeRelationalSource,
        runtime_instance_id: u64,
        invalidation_owner: Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
        canonical_subscription: CanonicalSubscription,
    ) -> Self {
        Self {
            runtime,
            runtime_instance_id,
            source,
            bridge_head: Arc::new(Mutex::new(None)),
            invalidation_owner,
            canonical_subscription,
        }
    }

    pub(super) fn lock_is_held_for_test(&self) -> bool {
        self.runtime.is_locked_for_test()
    }
    /// Construction reads only the owner's stable branch identity.
    ///
    /// Resolve only a branch identity here; Native alone selects the current
    /// head while excluding publication through the prepaid lookup install.
    pub(crate) fn mint_mark_cell_at_head(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        branch: &worth_relational::facade::history::BranchId,
    ) -> Result<
        (),
        crate::domain_computation::primary_graph::output_lineage::HeadCellRegistrationStop,
    > {
        self.with_runtime(execution, |runtime| {
            use crate::domain_computation::primary_graph::output_lineage::HeadCellRegistrationStop;
            let identity = runtime
                .branch_identity(branch)
                .map_err(HeadCellRegistrationStop::branch_identity_refused)?;
            self.invalidation_owner.mint_cell_at_head(
                self.canonical_subscription.get().ok_or(HeadCellRegistrationStop::Native(
                    worth_relational::facade::mvcc::PublicationCompanionRegistrationStop::RebindRequired,
                ))?,
                runtime,
                &identity,
            )
        })
    }

    /// Returns exact snapshot custody to its issuing owner. This is release,
    /// not a source read: even a refused advancement must settle retained facts.
    /// Release borrows the same actual Native owner after caller unwind.
    #[doc(hidden)]
    pub fn release_query_snapshot(
        &self,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) {
        self.runtime.with_runtime(|runtime| {
            crate::relational_snapshot_release::release_query_snapshot(runtime, snapshot)
        });
    }

    pub(crate) fn release_component_basis(
        &self,
        retention: worth_relational::facade::branch::RelationalBranchRetentionLease,
    ) -> Result<
        worth_relational::facade::branch::RelationalBranchRetentionReleaseReceipt,
        worth_relational::facade::branch::RelationalBranchRetentionReleaseDenial,
    > {
        self.runtime
            .with_runtime(|runtime| runtime.release_component_basis(retention))
    }

    /// Metadata read: fixed-size counters, without row traversal or request work.
    pub(crate) fn custom_invariant_candidate_input_counters(
        &self,
    ) -> worth_relational::facade::runtime::RelationalCandidateInputCounters {
        self.runtime
            .with_runtime(|runtime| runtime.custom_invariant_candidate_input_counters())
    }

    pub fn with_runtime<T>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: impl FnOnce(&RelationalRuntime) -> T,
    ) -> T {
        self.with_runtime_request(execution, |_, runtime| read(runtime))
    }

    pub fn with_runtime_request<T>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: impl FnOnce(&worth_execution::ExecutionRequest<'_, '_>, &RelationalRuntime) -> T,
    ) -> T {
        let mut read = Some(read);
        let mut output = None;
        self.with_runtime_erased(&mut |runtime| {
            let read = read.take().expect("runtime reader is called once");
            output = Some(read(execution, runtime));
        });
        output.expect("runtime reader completed")
    }

    fn with_runtime_erased(&self, read: &mut dyn FnMut(&RelationalRuntime)) {
        if crate::domain_computation::execution_observation::is_installed() {
            super::read_observation::record_read_for_test();
        }
        self.runtime.with_runtime(read);
    }

    /// A handle to this source's runtime that does not delay its close.
    pub fn downgrade_runtime(
        &self,
    ) -> worth_relational::facade::change_source::WeakRelationalRuntimeHandle {
        self.runtime.downgrade()
    }

    pub fn bridge_source(&self) -> RuntimeBridgeRelationalSource {
        self.source.clone()
    }

    pub(crate) fn bind_truth_partition(
        &mut self,
        graph_role: impl Into<Arc<str>>,
        partition: worth_relational::facade::identity::PartitionId,
        role: worth_foundational::facade::TruthPartitionRole,
    ) -> Result<(), RelationalBridgeSourceConfigurationError> {
        self.source = self
            .source
            .clone()
            .with_graph_partition(graph_role, partition, role)?;
        Ok(())
    }
}

/// Crate-boundary internal port for `WorthQueryRelationalSourceOwner` backing
/// identity, invalidation owner, and lifecycle methods. Never exported on
/// `worth-query-execution::facade` or Host.
pub trait RelationalSourceOwnerInternalPort: Sized {
    fn with_invalidation_owner(
        runtime: RelationalRuntime,
        graph_role: impl Into<Arc<str>>,
        invalidation_owner: Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
    ) -> Result<Self, WorthQueryRelationalSourceInstallationDenial>;
    fn runtime_instance_id(&self) -> u64;
    fn invalidation_owner_ref(&self) -> &Arc<dyn crate::ports::RelationalSourceInvalidationPort>;
    fn mint_mark_cell_at_head(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        branch: &worth_relational::facade::history::BranchId,
    ) -> Result<
        (),
        crate::domain_computation::primary_graph::output_lineage::HeadCellRegistrationStop,
    >;
    fn release_component_basis(
        &self,
        retention: worth_relational::facade::branch::RelationalBranchRetentionLease,
    ) -> Result<
        worth_relational::facade::branch::RelationalBranchRetentionReleaseReceipt,
        worth_relational::facade::branch::RelationalBranchRetentionReleaseDenial,
    >;
    fn custom_invariant_candidate_input_counters(
        &self,
    ) -> worth_relational::facade::runtime::RelationalCandidateInputCounters;
    fn bind_truth_partition(
        &mut self,
        graph_role: impl Into<Arc<str>>,
        partition: worth_relational::facade::identity::PartitionId,
        role: worth_foundational::facade::TruthPartitionRole,
    ) -> Result<(), RelationalBridgeSourceConfigurationError>;
}

impl RelationalSourceOwnerInternalPort for WorthQueryRelationalSourceOwner {
    fn with_invalidation_owner(
        runtime: RelationalRuntime,
        graph_role: impl Into<Arc<str>>,
        invalidation_owner: Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
    ) -> Result<Self, WorthQueryRelationalSourceInstallationDenial> {
        Self::with_invalidation_owner(runtime, graph_role, invalidation_owner)
    }

    fn runtime_instance_id(&self) -> u64 {
        self.runtime_instance_id
    }

    fn invalidation_owner_ref(&self) -> &Arc<dyn crate::ports::RelationalSourceInvalidationPort> {
        &self.invalidation_owner
    }

    fn mint_mark_cell_at_head(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        branch: &worth_relational::facade::history::BranchId,
    ) -> Result<
        (),
        crate::domain_computation::primary_graph::output_lineage::HeadCellRegistrationStop,
    > {
        Self::mint_mark_cell_at_head(self, execution, branch)
    }

    fn release_component_basis(
        &self,
        retention: worth_relational::facade::branch::RelationalBranchRetentionLease,
    ) -> Result<
        worth_relational::facade::branch::RelationalBranchRetentionReleaseReceipt,
        worth_relational::facade::branch::RelationalBranchRetentionReleaseDenial,
    > {
        Self::release_component_basis(self, retention)
    }

    fn custom_invariant_candidate_input_counters(
        &self,
    ) -> worth_relational::facade::runtime::RelationalCandidateInputCounters {
        Self::custom_invariant_candidate_input_counters(self)
    }

    fn bind_truth_partition(
        &mut self,
        graph_role: impl Into<Arc<str>>,
        partition: worth_relational::facade::identity::PartitionId,
        role: worth_foundational::facade::TruthPartitionRole,
    ) -> Result<(), RelationalBridgeSourceConfigurationError> {
        Self::bind_truth_partition(self, graph_role, partition, role)
    }
}

mod court_doors_for_test;

pub(super) fn branch_read_stop(
    stop: worth_execution::MapKernelStop,
) -> worth_relational::facade::branch::RelationalBranchBasisDenial {
    use worth_relational::facade::branch::RelationalBranchBasisDenial as Denial;
    match stop {
        worth_execution::MapKernelStop::Cancelled => Denial::Cancelled,
        worth_execution::MapKernelStop::DeadlineElapsed => Denial::TimedOut,
        _ => Denial::OwnerUnavailable,
    }
}

worth_query_admission::query_denial_report!(WorthQueryRelationalSourceInstallationDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::BridgeConfiguration(..) => description!(
            "query.runtime.relational_source_installation.bridge_configuration",
            InvalidInput,
            "Relational source installation: bridge configuration.",
        ),
        Self::CompanionRegistration(..) => description!(
            "query.runtime.relational_source_installation.companion_registration",
            InvalidInput,
            "Relational source installation: companion registration.",
        ),
    }
});

impl std::error::Error for WorthQueryRelationalSourceInstallationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::BridgeConfiguration(_) => None,
            Self::CompanionRegistration(cause) => Some(cause),
        }
    }
}
