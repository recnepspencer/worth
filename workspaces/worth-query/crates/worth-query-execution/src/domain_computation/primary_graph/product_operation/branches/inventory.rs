//! Fresh selectors come from World's admitted cells, never stored live descriptors.
use super::WorthQueryApplicationProductBranches;
use crate::basis::{WorthQueryProductBranch, WorthQueryWorkspaceBranchName};
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryForeignAdvancementPhase,
};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::{
    ObservedProductBranches, ProductBranchInventoryDenial, RuntimeWorldServiceDenial,
};
/// Retains the actual request-funded World observations for this membership cut.
/// Concurrently moving branches need ordinary selection before domain work.
pub struct WorthQueryProductBranchInventory {
    observed: ObservedProductBranches,
}
impl WorthQueryProductBranchInventory {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = WorthQueryProductBranch> + '_ {
        self.observed
            .branches()
            .iter()
            .map(|branch| WorthQueryProductBranch::from_occurrence(branch.lifecycle_incarnation()))
    }

    pub fn find_by_name(&self, name: &str) -> Option<WorthQueryProductBranch> {
        self.observed
            .branches()
            .iter()
            .find(|branch| branch.branch_identity().name().as_str() == name)
            .map(|branch| WorthQueryProductBranch::from_occurrence(branch.lifecycle_incarnation()))
    }
}
#[derive(Debug)]
pub enum WorthQueryProductBranchInventoryDenial {
    ForeignPhase(WorthQueryForeignAdvancementPhase),
    World(RuntimeWorldServiceDenial<ProductBranchInventoryDenial>),
}
impl<Schema: ApplicationSchema> WorthQueryApplicationProductBranches<'_, Schema> {
    /// Discover current branch selectors, including siblings admitted from Home.
    /// Persisted comparison descriptions do not replace the Complete Home image.
    pub fn inventory(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryProductBranchInventory, WorthQueryProductBranchInventoryDenial> {
        let runtime = self.application.inner.runtime.product_runtime_ref();
        let execution = phase
            .execution_request_for(runtime)
            .map_err(WorthQueryProductBranchInventoryDenial::ForeignPhase)?;
        use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
        let observed = runtime
            .owner_ref()
            .observation_port()
            .observe_installed_product_branches(&execution)
            .map_err(WorthQueryProductBranchInventoryDenial::World)?;
        Ok(WorthQueryProductBranchInventory { observed })
    }
}

impl<Schema: ApplicationSchema> WorthQueryApplicationProductBranches<'_, Schema> {
    /// Find live gesture forks that have never been adopted as the root.
    #[doc(hidden)]
    pub fn unsettled_workspace_gestures(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<Vec<WorthQueryProductBranch>, WorthQueryProductBranchInventoryDenial> {
        let runtime = self.application.inner.runtime.product_runtime_ref();
        let execution = phase
            .execution_request_for(runtime)
            .map_err(WorthQueryProductBranchInventoryDenial::ForeignPhase)?;
        self.recoverable_workspace_gestures(&execution)
    }

    /// The same, read on an opening's own request. No advancement is needed to
    /// find that there is nothing to recover.
    #[doc(hidden)]
    pub fn recoverable_workspace_gestures(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Vec<WorthQueryProductBranch>, WorthQueryProductBranchInventoryDenial> {
        use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
        let runtime = self.application.inner.runtime.product_runtime_ref();
        let installed = runtime
            .owner_ref()
            .observation_port()
            .installed_product_branches(execution)
            .map_err(WorthQueryProductBranchInventoryDenial::World)?;
        Ok(installed
            .branches()
            .iter()
            .filter(|branch| {
                !branch.served_as_root()
                    && !branch.is_archived()
                    && WorthQueryWorkspaceBranchName::parse(
                        branch.branch_identity().name().as_str(),
                    )
                    .is_some()
            })
            .map(|branch| WorthQueryProductBranch::from_occurrence(branch.lifecycle_incarnation()))
            .collect())
    }
}
