use super::*;

impl RuntimeBridge {
    pub(crate) fn new(
        policy: BridgeRuntimePolicy,
        diagnostic_sink: Arc<dyn worth_execution::report::DiagnosticSink>,
        committed_patch_source: Arc<dyn CommittedPatchSource>,
        snapshot_read_source: Arc<dyn SnapshotReadSource>,
        signal_sink: Option<Arc<dyn InvalidationSink>>,
        truth_branch_head_source: Option<Arc<dyn TruthBranchHeadSource>>,
        writeback_authority: Option<Arc<dyn TruthWritebackAuthority>>,
        snapshot_reader_pool: Option<Arc<dyn SnapshotReaderPool>>,
        source_registry: AdmittedSourceRegistry,
        source_adapter: Option<Arc<dyn BridgeSourceAdapter>>,
        mapping_registry: FrozenMappingRegistry,
        aspect_registry: FrozenAspectMappingRegistry,
        semantic_dependency_registry: crate::correspondence::AdmittedSemanticDependencyRegistry,
    ) -> Self {
        let diagnostics = BridgeDiagnosticsFacade::new(policy, diagnostic_sink);
        let authoritative_source_profile = committed_patch_source.authoritative_source_profile();
        let signal_runtime_key = fresh_signal_runtime_key();
        let signal_runtime_custody =
            crate::signal_runtime::BridgeSignalRuntimeCustody::affine(signal_runtime_key);
        Self {
            diagnostics,
            policy,
            committed_patch_source,
            authoritative_source_profile,
            snapshot_read_source,
            snapshot_reader_pool,
            signal_sink,
            truth_branch_head_source,
            writeback_authority,
            committed_writebacks: Default::default(),
            source_registry,
            source_adapter,
            mapping_registry,
            aspect_registry,
            signal_runtime_key,
            live_subscriptions: Default::default(),
            signal_runtime_custody,
            idle_request_lanes: Default::default(),
            signal_aspect_lowering_owner: worth_signal::facade::SignalAspectLoweringOwner::fresh(),
            execution_basis_reservations: Default::default(),
            correspondence_allocations: Default::default(),
            semantic_dependency_registry,
        }
    }
}
