use std::sync::Arc;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_query::facade::ports::ConditionalRuntimeInstallationDenialInternalPort as _;

use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledPackageIndex, WorthQueryInstalledPackageIndexRelation,
};

use super::signal_decision_reentry::WorthQueryConditionalTruthBasis;
use super::{
    WorthQueryConditionalRuntimeInstallationDenial,
    WorthQueryConditionalRuntimeInstallationDenialKind,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// Receipt from rebuilding a runtime's conditional state for the same
/// installation.
///
/// Reports how many bindings and temporal intents were reconstructed and the
/// work spent. It is descriptive and grants nothing.
#[derive(Clone)]
pub struct WorthQueryConditionalRuntimeReinstallationReceipt {
    lower_runtime_reconstitution:
        worth_runtime_bridge::facade::BridgeConditionalRuntimeReconstitutionReport,
    reconstructed_binding_count: usize,
    reconstructed_intent_count: usize,
    examined_candidate_count: usize,
    projected_record_count: usize,
    projected_field_count: usize,
    total_work_units: usize,
    successor_invalidation_installation: super::super::WorthQueryGranularInvalidationInstallation,
}

impl std::fmt::Debug for WorthQueryConditionalRuntimeReinstallationReceipt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryConditionalRuntimeReinstallationReceipt")
            .field(
                "lower_runtime_reconstitution",
                &self.lower_runtime_reconstitution,
            )
            .field(
                "reconstructed_binding_count",
                &self.reconstructed_binding_count,
            )
            .field(
                "reconstructed_intent_count",
                &self.reconstructed_intent_count,
            )
            .field("total_work_units", &self.total_work_units)
            .finish_non_exhaustive()
    }
}

impl WorthQueryConditionalRuntimeReinstallationReceipt {
    pub const fn lower_runtime_reconstitution(
        &self,
    ) -> worth_runtime_bridge::facade::BridgeConditionalRuntimeReconstitutionReport {
        self.lower_runtime_reconstitution
    }

    pub const fn reconstructed_binding_count(&self) -> usize {
        self.reconstructed_binding_count
    }

    /// Authoritative temporal intents projected during this reconstructive pass.
    pub const fn reconstructed_intent_count(&self) -> usize {
        self.reconstructed_intent_count
    }

    pub const fn examined_candidate_count(&self) -> usize {
        self.examined_candidate_count
    }
    pub const fn projected_record_count(&self) -> usize {
        self.projected_record_count
    }
    pub const fn projected_field_count(&self) -> usize {
        self.projected_field_count
    }
    pub const fn total_work_units(&self) -> usize {
        self.total_work_units
    }

    /// Exact successor installation minted by this reconstructive transition.
    #[doc(hidden)]
    pub const fn successor_invalidation_installation(
        &self,
    ) -> &super::super::WorthQueryGranularInvalidationInstallation {
        &self.successor_invalidation_installation
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    /// Rebuilds volatile Bridge/Signal state only when the presented
    /// installation is exactly the installation already owning this runtime.
    pub fn reinstall_conditional_runtime(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        product_branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<
        WorthQueryConditionalRuntimeReinstallationReceipt,
        WorthQueryConditionalRuntimeInstallationDenial,
    > {
        let current = self.inner.runtime.retain_installed_packages();
        self.reinstall_conditional_runtime_for_installation(execution, current, product_branch)
    }

    /// Rebuilds derived conditional state for one explicitly presented
    /// installation candidate. A changed generation or meaning cannot inherit
    /// incumbent typed bindings and therefore fails closed with RebindRequired.
    pub fn reinstall_conditional_runtime_for_installation(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: Arc<WorthQueryInstalledPackageIndex>,
        product_branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<
        WorthQueryConditionalRuntimeReinstallationReceipt,
        WorthQueryConditionalRuntimeInstallationDenial,
    > {
        require_equivalent_installation(self.inner.runtime.installed_packages(), &candidate)?;
        let selected = self
            .on_branch(product_branch)
            .select_with_request(execution)
            .map_err(|denial| match denial {
                crate::basis::WorthQueryProductBranchAdmissionDenial::Stopped(stop) => {
                    super::temporal_reconstruction::denial::read_stopped(stop)
                }
                refused @ (crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(_)
                | crate::basis::WorthQueryProductBranchAdmissionDenial::BridgeBasis(_)
                | crate::basis::WorthQueryProductBranchAdmissionDenial::Activation(_)) => {
                    bridge_denial(format!("product selection failed: {refused:?}"))
                }
            })?;
        let truth = WorthQueryConditionalTruthBasis::from_selected(selected.into_inner());
        let mut bridge_candidate = self
            .inner
            .runtime
            .bridge_ref()
            .conditional()
            .memory()
            .and_then(|owner| owner.prepare_conditional_reconstitution(truth.signal_basis()))
            .map_err(|denial| {
                WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
                    WorthQueryConditionalRuntimeInstallationDenialKind::BridgeConditional(
                        Box::new(denial.kind()),
                    ),
                    denial.detail(),
                )
            })?;
        let mut registry = self
            .conditional_cleanup
            .routes
            .operations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .snapshot();
        let mut prepared = registry.prepare_derived_runtime_reinstallation(
            execution,
            self,
            &mut bridge_candidate,
            truth.product(),
        )?;
        let reconstructed_intent_count = prepared
            .values()
            .map(|binding| binding.reconstructed_intent_count)
            .sum();
        registry.reconcile_prepared_runtime_reinstallation(&mut bridge_candidate, &mut prepared)?;
        let lower_runtime_reconstitution = self
            .inner
            .runtime
            .bridge_ref()
            .conditional_lifecycle()
            .and_then(|mut owner| owner.activate_conditional_reconstitution(bridge_candidate))
            .map_err(|denial| {
                WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
                    WorthQueryConditionalRuntimeInstallationDenialKind::BridgeConditional(
                        Box::new(denial.kind()),
                    ),
                    denial.detail(),
                )
            })?;
        registry.apply_derived_runtime_reinstallation(prepared)?;
        self.inner
            .runtime
            .granular_invalidation_ref()
            .advance_runtime_generation();
        let work = registry.reconstruction_work();
        Ok(WorthQueryConditionalRuntimeReinstallationReceipt {
            lower_runtime_reconstitution,
            reconstructed_binding_count: registry.len(),
            reconstructed_intent_count,
            examined_candidate_count: work.examined_candidates,
            projected_record_count: work.projected_records,
            projected_field_count: work.projected_fields,
            total_work_units: work.total_work_units,
            successor_invalidation_installation: self
                .inner
                .runtime
                .granular_invalidation_ref()
                .current(),
        })
    }
}

fn require_equivalent_installation(
    current: &WorthQueryInstalledPackageIndex,
    candidate: &WorthQueryInstalledPackageIndex,
) -> Result<(), WorthQueryConditionalRuntimeInstallationDenial> {
    match current.relation_to(candidate) {
        WorthQueryInstalledPackageIndexRelation::EquivalentGeneration => Ok(()),
        WorthQueryInstalledPackageIndexRelation::ExactSuccessor => Err(rebind(
            "successor installation requires fresh typed conditional bindings",
        )),
        WorthQueryInstalledPackageIndexRelation::SameGenerationMeaningChanged => Err(rebind(
            "candidate installation changed meaning within the current generation",
        )),
        WorthQueryInstalledPackageIndexRelation::ForeignRuntime => {
            Err(rebind("candidate installation belongs to another runtime"))
        }
        WorthQueryInstalledPackageIndexRelation::NonSuccessorGeneration => Err(rebind(
            "candidate installation is not the exact current or successor generation",
        )),
    }
}

fn rebind(detail: impl Into<String>) -> WorthQueryConditionalRuntimeInstallationDenial {
    WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
        WorthQueryConditionalRuntimeInstallationDenialKind::RebindRequired,
        detail,
    )
}

fn bridge_denial(detail: impl Into<String>) -> WorthQueryConditionalRuntimeInstallationDenial {
    WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
        WorthQueryConditionalRuntimeInstallationDenialKind::BridgeRejected,
        detail,
    )
}
