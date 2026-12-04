//! Operator-only census of the installed Relational source.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::inspection::{
    RelationalBranchSharingInspectionDenial, RelationalMvccCostScope,
    RelationalMvccCounterObservation, RelationalRetainedStorageInspectionDenial,
    RelationalRetainedStorageSharingObservation, ResidencyPressureSnapshot,
};
use {
    worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

/// Resident authoritative owner footprint at a settled publication epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorthQueryRetainedStorageDiagnostics {
    pub current_roots: usize,
    pub held_roots: usize,
    pub reclaimable_roots: usize,
    pub catalog_artifacts: usize,
    pub residency_pressure: Option<ResidencyPressureSnapshot>,
    /// Unique allocations reachable from live branch heads.
    pub current_root_authoritative_bytes: u64,
    pub held_history_only_authoritative_bytes: u64,
    pub reclaimable_only_authoritative_bytes: u64,
    pub catalog_owner_footprint_bytes: u64,
    pub authoritative_owner_footprint_bytes: u64,
    /// The sum of the authoritative root bytes attributed to each live branch.
    pub logical_current_root_authoritative_bytes: u64,
    /// The deduplicated physical root allocation total over the same branches.
    pub unique_current_root_authoritative_bytes: u64,
}

#[derive(Debug)]
pub enum WorthQueryRetainedStorageDiagnosticsDenial {
    Advancement(WorthQueryAdvancementDenial),
    PublicationBusy,
    InventoryUnavailable,
    ByteBoundOverflow,
    Branch(crate::basis::WorthQueryProductBranchAdmissionDenial),
    Counters(RelationalBranchSharingInspectionDenial),
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn capture_storage_counter_scope(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<RelationalMvccCostScope, WorthQueryRetainedStorageDiagnosticsDenial> {
        use WorthQueryRetainedStorageDiagnosticsDenial as Denial;
        let execution = phase
            .checked_execution_request_for(&self.runtime.product_runtime)
            .map_err(Denial::Advancement)?;
        let selected = self
            .on_branch(branch)
            .select(phase)
            .map_err(Denial::Branch)?;
        let identity = selected.product().relational_basis().identity().clone();
        Ok(self
            .runtime
            .primary_provider
            .graph_ref()
            .with_runtime(&execution, |runtime| {
                RelationalMvccCostScope::capture(runtime, vec![identity])
            }))
    }

    pub fn observe_storage_counters(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        baseline: &RelationalMvccCostScope,
    ) -> Result<RelationalMvccCounterObservation, WorthQueryRetainedStorageDiagnosticsDenial> {
        use WorthQueryRetainedStorageDiagnosticsDenial as Denial;
        let execution = phase
            .checked_execution_request_for(&self.runtime.product_runtime)
            .map_err(Denial::Advancement)?;
        self.runtime
            .primary_provider
            .graph_ref()
            .with_runtime(&execution, |runtime| {
                runtime.observe_mvcc_counters(baseline)
            })
            .map_err(Denial::Counters)
    }

    pub fn inspect_retained_storage(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial>
    {
        use WorthQueryRetainedStorageDiagnosticsDenial as Denial;
        let execution = phase
            .checked_execution_request_for(&self.runtime.product_runtime)
            .map_err(Denial::Advancement)?;
        self.runtime
            .primary_provider
            .graph_ref()
            .with_runtime(&execution, |runtime| {
                runtime
                    .observe_retained_storage_with_sharing()
                    .map(|observation| {
                        WorthQueryRetainedStorageDiagnostics::from_native(
                            observation,
                            runtime.residency_pressure(),
                        )
                    })
            })
            .map_err(|cause| match cause {
                RelationalRetainedStorageInspectionDenial::PublicationBusy => {
                    Denial::PublicationBusy
                }
                RelationalRetainedStorageInspectionDenial::OwnerInventory(
                    RelationalBranchSharingInspectionDenial::AuthoritativeByteBoundOverflow,
                ) => Denial::ByteBoundOverflow,
                RelationalRetainedStorageInspectionDenial::OwnerInventory(_) => {
                    Denial::InventoryUnavailable
                }
            })
    }
}

impl WorthQueryRetainedStorageDiagnostics {
    fn from_native(
        observation: RelationalRetainedStorageSharingObservation,
        residency_pressure: Option<ResidencyPressureSnapshot>,
    ) -> Self {
        let retained = observation.retained;
        Self {
            current_roots: retained.current_roots,
            held_roots: retained.held_roots,
            reclaimable_roots: retained.reclaimable_roots,
            catalog_artifacts: retained.catalog_artifacts,
            residency_pressure,
            current_root_authoritative_bytes: retained.current_root_authoritative_bytes,
            held_history_only_authoritative_bytes: retained.held_history_only_authoritative_bytes,
            reclaimable_only_authoritative_bytes: retained.reclaimable_only_authoritative_bytes,
            catalog_owner_footprint_bytes: retained.catalog_owner_footprint_bytes,
            authoritative_owner_footprint_bytes: retained.authoritative_owner_footprint_bytes,
            logical_current_root_authoritative_bytes: observation
                .logical_current_root_authoritative_bytes,
            unique_current_root_authoritative_bytes: observation
                .unique_current_root_authoritative_bytes,
        }
    }
}
