use super::*;

pub use crate::home_retirement::{
    BridgeHomeRetirementDenial, BridgeHomeRetirementProgress, RetiredRuntimeBridge,
    RetiringRuntimeBridge, RetiringWorldCorrespondence,
};
mod continuity_planning;
mod debug;
mod diagnostics;
mod execution_entries;
mod historical_and_replay;
use crate::signal_runtime::fresh_signal_runtime_key;
mod home_program_mapping;
pub use home_program_mapping::BridgeHomeProgramMappingDenial;
mod policy;
mod routing_and_bulk;
mod source;
pub use source::{
    BridgeAsyncWritebackOutcome, BridgeAsyncWritebackSubmission, BridgeSignalRecipe,
    BridgeSignalRecipeAsyncAdmission, BridgeSignalRecipeBinding, BridgeSignalRecipeObservation,
    BridgeSignalWake, PreparedBridgeAsyncWriteback,
};
mod promoted_temporal_basis;
mod subscription;
mod writeback;
pub use writeback::{
    BridgeConditionalWritebackReceipt, BridgeConditionalWritebackSource,
    PreparedBridgeConditionalWriteback,
};

#[derive(Clone)]
pub struct RuntimeBridge {
    pub(crate) policy: BridgeRuntimePolicy,
    pub(crate) diagnostics: BridgeDiagnosticsFacade,
    pub(crate) committed_patch_source: Arc<dyn CommittedPatchSource>,
    pub(crate) authoritative_source_profile:
        Option<crate::input::envelope::BridgeAuthoritativeSourceProfile>,
    pub(crate) snapshot_read_source: Arc<dyn SnapshotReadSource>,
    pub(crate) snapshot_reader_pool: Option<Arc<dyn SnapshotReaderPool>>,
    pub(crate) signal_sink: Arc<dyn InvalidationSink>,
    pub(crate) truth_branch_head_source: Option<Arc<dyn TruthBranchHeadSource>>,
    pub(crate) continuity_lineage_source: Option<Arc<dyn ContinuityLineageSource>>,
    pub(crate) writeback_authority: Option<Arc<dyn TruthWritebackAuthority>>,
    pub(crate) source_registry: AdmittedSourceRegistry,
    pub(crate) source_adapter: Option<Arc<dyn BridgeSourceAdapter>>,
    pub(crate) mapping_registry: FrozenMappingRegistry,
    pub(crate) aspect_registry: FrozenAspectMappingRegistry,
    pub(crate) subscription_family_registry: FrozenSubscriptionFamilyRegistry,
    pub(crate) live_subscriptions: Arc<crate::subscription::live::BridgeLiveSubscriptionEngine>,
    pub(crate) signal_runtime_key: u64,
    pub(crate) signal_runtime_custody: crate::signal_runtime::BridgeSignalRuntimeCustody,
    pub(crate) signal_aspect_lowering_owner: worth_signal::facade::SignalAspectLoweringOwner,
    pub(crate) execution_basis_reservations:
        std::sync::Arc<crate::execution_basis::BridgeExecutionBasisReservationRegistry>,
    pub(crate) correspondence_allocations:
        crate::correspondence::SharedCorrespondenceAllocationRegistry,
    pub(crate) semantic_dependency_registry:
        crate::correspondence::AdmittedSemanticDependencyRegistry,
}

impl std::fmt::Debug for RuntimeBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeBridge")
            .field("policy", &self.policy)
            .field(
                "has_truth_branch_head_source",
                &self.truth_branch_head_source.is_some(),
            )
            .field(
                "has_continuity_lineage_source",
                &self.continuity_lineage_source.is_some(),
            )
            .field(
                "has_writeback_authority",
                &self.writeback_authority.is_some(),
            )
            .field(
                "has_snapshot_reader_pool",
                &self.snapshot_reader_pool.is_some(),
            )
            .field("has_source_adapter", &self.source_adapter.is_some())
            .field(
                "source_contract_count",
                &self.source_registry.contracts().len(),
            )
            .field(
                "subscription_family_count",
                &self.subscription_family_registry.registrations().len(),
            )
            .finish()
    }
}

impl RuntimeBridge {
    /// Creates a request-local managed-execution lane over the same installed
    /// truth adapters and mapping authority.
    ///
    /// Signal execution is runtime-affine, so server requests that may execute
    /// on different worker threads must not share one live Signal runtime.
    /// The fork retains installed semantic configuration while minting fresh
    /// Signal ownership and execution-basis reservations.
    pub fn fork_managed_request_lane(&self) -> Self {
        let mut lane = self.clone();
        lane.signal_runtime_key = fresh_signal_runtime_key();
        lane.signal_runtime_custody =
            crate::signal_runtime::BridgeSignalRuntimeCustody::affine(lane.signal_runtime_key);
        lane.live_subscriptions = Default::default();
        lane.signal_aspect_lowering_owner =
            worth_signal::facade::SignalAspectLoweringOwner::fresh();
        lane.execution_basis_reservations = Default::default();
        lane
    }

    pub fn bind_signal_graph<'runtime, 'graph>(
        &'runtime self,
        graph: &'graph mut worth_signal::facade::SignalGraph,
    ) -> Result<
        crate::correspondence::BridgeSignalGraphBinding<'runtime, 'graph>,
        crate::correspondence::BridgeCorrespondenceRebindRequired,
    > {
        crate::correspondence::BridgeSignalGraphBinding::admit(self, graph)
    }
}
