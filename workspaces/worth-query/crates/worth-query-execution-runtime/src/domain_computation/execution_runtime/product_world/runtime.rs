use worth_relational::facade::branch::RelationalBranchLifecyclePort;
use worth_runtime_bridge::facade::RuntimeBridgeRelationalSource;
use worth_runtime_world::facade::{ProductBranchIdentity, ProductBranchIncarnation};

use std::sync::Arc;

use super::{
    activation::WorthQueryProductActivationRegistry,
    owner_cleanup::WorthQueryProductBranchOwnerCleanupRegistry,
};

#[derive(Debug)]
pub struct WorthQueryProductRootIdentity {
    pub(super) environments: std::sync::OnceLock<Arc<dyn super::EnvironmentGovernance>>,
    workspace_gestures: std::sync::Mutex<()>,
    /// Decides, for this runtime's World, who may move a protected reference.
    pub(super) reference_moves: std::sync::OnceLock<worth_proof::InstalledReferenceMoveOwner>,
}

#[derive(Clone)]
pub(crate) struct WorthQueryProductRuntimeFields {
    pub(super) branch_program_source_owner:
        Option<Arc<worth_proof::InstalledBranchProgramSourceOwner>>,
    pub(super) named_read_probe: Arc<super::read_consult::NamedReadProbe>,
    pub(crate) owner: super::world_ports::WorthQueryProductWorldPorts,
    pub(crate) activations: Arc<WorthQueryProductActivationRegistry>,
    pub(crate) clock:
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
    pub(crate) relational_lifecycle: RelationalBranchLifecyclePort,
    pub(crate) signal_basis: worth_signal::facade::branch::SignalBranchBasisPort<(), (), ()>,
    pub(super) observed: super::observed::ObservedSignal,
    pub(crate) signal_lifecycle: super::signal_lifecycle::SignalLifecycleServices,
    pub(crate) default_branch: ProductBranchIdentity,
    pub(crate) default_occurrence: ProductBranchIncarnation,
    pub(crate) root_identity: Arc<WorthQueryProductRootIdentity>,
    pub(crate) commit_pulse: super::commit_pulse::WorthQueryCommitPulse,
    pub(crate) recovered_root_authority:
        Option<Arc<worth_runtime_world::facade::RecoveredRuntimeWorldRootAuthority>>,
}

trait ProductRuntimeBacking: Send + Sync {
    fn as_fields(&self) -> &WorthQueryProductRuntimeFields;
    fn as_fields_mut(&mut self) -> &mut WorthQueryProductRuntimeFields;
}

impl ProductRuntimeBacking for WorthQueryProductRuntimeFields {
    fn as_fields(&self) -> &WorthQueryProductRuntimeFields {
        self
    }

    fn as_fields_mut(&mut self) -> &mut WorthQueryProductRuntimeFields {
        self
    }
}

/// One live Query composition of World and its exact source-observation custody.
///
/// Application and installed-domain entry points select through this owner. The
/// default branch is a caller convenience; World alone resolves its current head.
#[derive(Clone)]
pub struct WorthQueryProductRuntime {
    pub(crate) home_maintenance: Option<Arc<dyn crate::ports::HomeMaintenanceAfterAdvancement>>,
    pub(crate) source: Option<RuntimeBridgeRelationalSource>,
    pub(crate) owner_cleanup: WorthQueryProductBranchOwnerCleanupRegistry,
    inner: Arc<dyn ProductRuntimeBacking>,
}

impl WorthQueryProductRuntime {
    pub(crate) fn fields(&self) -> &WorthQueryProductRuntimeFields {
        self.inner.as_fields()
    }

    pub(crate) fn fields_mut(&mut self) -> &mut WorthQueryProductRuntimeFields {
        Arc::get_mut(&mut self.inner)
            .expect("unique product runtime before sharing")
            .as_fields_mut()
    }

    pub(crate) fn source(&self) -> &RuntimeBridgeRelationalSource {
        self.source
            .as_ref()
            .expect("only serving product exposes its source")
    }
    #[doc(hidden)]
    pub fn integration_managed_run_admission<'runtime>(
        &'runtime self,
        query: &'runtime crate::domain_computation::WorthQueryExecutionRuntime,
        bridge: &'runtime worth_runtime_bridge::facade::RuntimeBridge,
    ) -> crate::domain_computation::WorthQueryManagedRunAdmission<'runtime> {
        query.managed_run_admission(bridge, self.source())
    }

    pub(super) fn from_parts(
        owner: super::world_ports::WorthQueryProductWorldPorts,
        source: RuntimeBridgeRelationalSource,
        activations: WorthQueryProductActivationRegistry,
        clock: worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
        relational_lifecycle: RelationalBranchLifecyclePort,
        signal_basis: worth_signal::facade::branch::SignalBranchBasisPort<(), (), ()>,
        signal_lifecycle: super::signal_lifecycle::SignalLifecycleServices,
        observed_writer: super::observed::ObservedSignalWriter,
        owner_cleanup: WorthQueryProductBranchOwnerCleanupRegistry,
        default_branch: ProductBranchIdentity,
        default_occurrence: ProductBranchIncarnation,
        recovered_root_authority: Option<
            Arc<worth_runtime_world::facade::RecoveredRuntimeWorldRootAuthority>,
        >,
    ) -> Self {
        #[cfg(not(test))]
        let _ = default_branch;
        Self {
            home_maintenance: None,
            source: Some(source),
            owner_cleanup,
            inner: Arc::new(WorthQueryProductRuntimeFields {
                branch_program_source_owner: None,
                owner,
                named_read_probe: Arc::default(),
                activations: Arc::new(activations),
                observed: super::observed::ObservedSignal::new(&clock, observed_writer),
                clock,
                relational_lifecycle,
                signal_basis,
                signal_lifecycle,
                default_branch,
                default_occurrence,
                root_identity: Arc::new(WorthQueryProductRootIdentity {
                    environments: std::sync::OnceLock::new(),
                    workspace_gestures: std::sync::Mutex::new(()),
                    reference_moves: std::sync::OnceLock::new(),
                }),
                commit_pulse: super::commit_pulse::WorthQueryCommitPulse::new(),
                recovered_root_authority,
            }),
        }
    }

    /// This root's committed-publication pulse: its version advances after
    /// each product advancement that published, for cheap change detection
    /// and commit wake-ups. It records no commit.
    pub fn commit_pulse(&self) -> super::commit_pulse::WorthQueryCommitPulse {
        self.fields().commit_pulse.clone()
    }

    /// Serialize publishing gesture forks with branch transfers that inspect them.
    #[doc(hidden)]
    pub fn workspace_gesture_turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.fields()
            .root_identity
            .workspace_gestures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn owns_branch_selector(&self, branch: crate::basis::WorthQueryProductBranch) -> bool {
        branch.occurrence().owner_identity() == self.fields().owner.owner_identity()
    }

    #[doc(hidden)]
    pub fn admit_signal_reading_topology(
        &self,
        branch: &worth_runtime_world::facade::ProductBranchObservation,
        reading: &worth_signal::facade::durability::InstalledSignalReading,
    ) -> Result<(), worth_signal::facade::branch::SignalBranchBasisReadmissionDenial> {
        self.fields()
            .signal_basis
            .admit_reading_topology(branch.basis().signal_basis(), reading)
    }

    #[doc(hidden)]
    pub fn signal_nodes_copied_on_forks(&self) -> Option<u64> {
        self.fields()
            .signal_basis
            .owner_service_cost_snapshot()
            .ok()
            .map(|cost| cost.forked_mutable_graph_nodes_copied())
    }

    /// Query token for the installed root product occurrence.
    pub fn root_product_branch(&self) -> crate::basis::WorthQueryProductBranch {
        let fields = self.fields();
        let occurrence = fields
            .owner
            .branch_port()
            .root_product_occurrence()
            .unwrap_or(fields.default_occurrence);
        crate::basis::WorthQueryProductBranch::from_occurrence(occurrence)
    }

    #[doc(hidden)]
    pub fn integration_owns_product_branch(
        &self,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> bool {
        branch.occurrence().owner_identity() == self.fields().owner.owner_identity()
    }

    pub(crate) fn default_branch(&self) -> &ProductBranchIdentity {
        &self.fields().default_branch
    }

    pub(crate) fn reserve_public_branch_ordinal(
        &self,
    ) -> Result<
        u64,
        worth_runtime_world::facade::RuntimeWorldServiceDenial<
            worth_runtime_world::facade::RuntimeWorldBranchAdmissionDenial,
        >,
    > {
        self.fields()
            .owner
            .branch_port()
            .reserve_creation_name_ordinal()
    }

    pub(crate) fn root_identity(&self) -> Arc<WorthQueryProductRootIdentity> {
        Arc::clone(&self.fields().root_identity)
    }
}

pub(crate) mod branch_lifecycle_internal_port;
pub(crate) mod internal_port;
mod operation_control;

mod court_doors_for_test;
