use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_execution_contracts::facade::runtime_time::WorthQueryRuntimeClock;
use worth_query_installation::facade::{
    WorthQueryAdmittedPortableDomainPackage, WorthQueryInstallationGeneration,
    WorthQueryInstallationRuntimeIdentity, WorthQueryInstalledPackageIndex,
    WorthQueryInstalledPackageIndexDenial, WorthQueryInstalledPackageIndexRelation,
};

use super::{
    WorthQueryApplicationQueryResourceProfile, WorthQueryBranchCoordinationResourceProfile,
    WorthQueryExecutionRuntimeInstallation, WorthQueryOutputDemandResourceProfile,
    WorthQueryRuntimeAuthorityIdentity,
};
/// Execution-owned root for one installed Query operating world.
///
/// The root retains the exact installed package index that later operation
/// binding and provider routing consume. It is not reconstructible from an
/// index digest or workspace label.
pub struct WorthQueryExecutionRuntime {
    pub(crate) managed_run_custody:
        crate::domain_computation::managed_run::durable_custody::ManagedRunCustodyRegistry,
    authority_identity: WorthQueryRuntimeAuthorityIdentity,
    installed_packages: Arc<WorthQueryInstalledPackageIndex>,
    current_generation: Arc<AtomicU64>,
    primary_graph: Option<Box<dyn std::any::Any + Send + Sync>>,
    application_query_resources: WorthQueryApplicationQueryResourceProfile,
    output_demand_resources: WorthQueryOutputDemandResourceProfile,
    branch_coordination_resources: WorthQueryBranchCoordinationResourceProfile,
    clock: WorthQueryRuntimeClock,
}

/// Move-only construction authority for one execution runtime.
///
/// Provider installation may borrow its identities, but only consuming the
/// installer can publish the runtime root.
pub struct WorthQueryExecutionRuntimeInstaller {
    authority_identity: WorthQueryRuntimeAuthorityIdentity,
    installation_runtime: WorthQueryInstallationRuntimeIdentity,
    application_query_resources: WorthQueryApplicationQueryResourceProfile,
    output_demand_resources: WorthQueryOutputDemandResourceProfile,
    branch_coordination_resources: WorthQueryBranchCoordinationResourceProfile,
    clock: WorthQueryRuntimeClock,
}

/// Borrow the graph installed at this execution root for typed Query downcast.
pub fn primary_graph_any(
    runtime: &WorthQueryExecutionRuntime,
) -> Option<&(dyn std::any::Any + Send + Sync)> {
    runtime.primary_graph.as_deref()
}

pub fn primary_graph_any_mut(
    runtime: &mut WorthQueryExecutionRuntime,
) -> Option<&mut (dyn std::any::Any + Send + Sync)> {
    runtime.primary_graph.as_deref_mut()
}

pub fn install_primary_graph_any(
    runtime: &mut WorthQueryExecutionRuntime,
    graph: Box<dyn std::any::Any + Send + Sync>,
) {
    runtime.primary_graph = Some(graph);
}

impl WorthQueryExecutionRuntimeInstaller {
    pub fn new() -> Self {
        Self {
            authority_identity: WorthQueryRuntimeAuthorityIdentity::mint(),
            installation_runtime: WorthQueryInstallationRuntimeIdentity::fresh(),
            application_query_resources: WorthQueryApplicationQueryResourceProfile::default(),
            output_demand_resources: WorthQueryOutputDemandResourceProfile::default(),
            branch_coordination_resources: WorthQueryBranchCoordinationResourceProfile::default(),
            clock: WorthQueryRuntimeClock::system(),
        }
    }

    pub fn application_query_resources(
        mut self,
        profile: WorthQueryApplicationQueryResourceProfile,
    ) -> Self {
        self.application_query_resources = profile;
        self
    }

    pub fn output_demand_resources(
        mut self,
        profile: WorthQueryOutputDemandResourceProfile,
    ) -> Self {
        self.output_demand_resources = profile;
        self
    }

    pub fn branch_coordination_resources(
        mut self,
        profile: WorthQueryBranchCoordinationResourceProfile,
    ) -> Self {
        self.branch_coordination_resources = profile;
        self
    }

    pub fn authority_identity(&self) -> WorthQueryRuntimeAuthorityIdentity {
        self.authority_identity
    }

    pub fn installation_runtime(&self) -> &WorthQueryInstallationRuntimeIdentity {
        &self.installation_runtime
    }

    pub fn install(
        self,
        generation: WorthQueryInstallationGeneration,
        packages: impl IntoIterator<Item = WorthQueryAdmittedPortableDomainPackage>,
    ) -> Result<WorthQueryExecutionRuntimeInstallation, WorthQueryInstalledPackageIndexDenial> {
        let retained_installation_runtime = self
            .installation_runtime
            .retain_for_execution_installation();
        let installed_packages = WorthQueryInstalledPackageIndex::build(
            self.installation_runtime,
            generation,
            packages,
        )?;
        Ok(WorthQueryExecutionRuntimeInstallation::new(
            WorthQueryExecutionRuntime {
                managed_run_custody: Default::default(),
                authority_identity: self.authority_identity,
                current_generation: Arc::new(AtomicU64::new(generation.ordinal())),
                installed_packages: Arc::new(installed_packages),
                primary_graph: None,
                application_query_resources: self.application_query_resources,
                output_demand_resources: self.output_demand_resources,
                branch_coordination_resources: self.branch_coordination_resources,
                clock: self.clock,
            },
            retained_installation_runtime,
        ))
    }
}

impl Default for WorthQueryExecutionRuntimeInstaller {
    fn default() -> Self {
        Self::new()
    }
}

impl WorthQueryExecutionRuntime {
    pub fn clock(&self) -> &WorthQueryRuntimeClock {
        &self.clock
    }

    pub const fn branch_coordination_resource_profile(
        &self,
    ) -> WorthQueryBranchCoordinationResourceProfile {
        self.branch_coordination_resources
    }

    pub const fn output_demand_resource_profile(&self) -> WorthQueryOutputDemandResourceProfile {
        self.output_demand_resources
    }

    pub const fn application_query_resource_profile(
        &self,
    ) -> WorthQueryApplicationQueryResourceProfile {
        self.application_query_resources
    }

    pub fn authority_identity(&self) -> WorthQueryRuntimeAuthorityIdentity {
        self.authority_identity
    }

    pub fn installed_packages(&self) -> &WorthQueryInstalledPackageIndex {
        &self.installed_packages
    }

    pub fn retain_installed_packages(&self) -> Arc<WorthQueryInstalledPackageIndex> {
        Arc::clone(&self.installed_packages)
    }

    pub(crate) fn retain_current_generation(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.current_generation)
    }

    pub fn commit_successor_installation(
        &mut self,
        successor: Arc<WorthQueryInstalledPackageIndex>,
    ) -> Result<(), WorthQueryExecutionInstallationCommitDenial> {
        match self.installed_packages.relation_to(&successor) {
            WorthQueryInstalledPackageIndexRelation::ExactSuccessor => {
                self.current_generation
                    .store(successor.generation().ordinal(), Ordering::Release);
                self.installed_packages = successor;
                Ok(())
            }
            WorthQueryInstalledPackageIndexRelation::ForeignRuntime => {
                Err(WorthQueryExecutionInstallationCommitDenial::ForeignRuntime)
            }
            WorthQueryInstalledPackageIndexRelation::EquivalentGeneration
            | WorthQueryInstalledPackageIndexRelation::SameGenerationMeaningChanged
            | WorthQueryInstalledPackageIndexRelation::NonSuccessorGeneration => {
                Err(WorthQueryExecutionInstallationCommitDenial::ExactSuccessorRequired)
            }
        }
    }

    pub fn replace_rebuilt_installation(
        &mut self,
        rebuilt: Arc<WorthQueryInstalledPackageIndex>,
    ) -> Result<(), WorthQueryExecutionInstallationCommitDenial> {
        match self.installed_packages.relation_to(&rebuilt) {
            WorthQueryInstalledPackageIndexRelation::EquivalentGeneration => {
                self.current_generation
                    .store(rebuilt.generation().ordinal(), Ordering::Release);
                self.installed_packages = rebuilt;
                Ok(())
            }
            WorthQueryInstalledPackageIndexRelation::ForeignRuntime => {
                Err(WorthQueryExecutionInstallationCommitDenial::ForeignRuntime)
            }
            WorthQueryInstalledPackageIndexRelation::SameGenerationMeaningChanged
            | WorthQueryInstalledPackageIndexRelation::ExactSuccessor
            | WorthQueryInstalledPackageIndexRelation::NonSuccessorGeneration => {
                Err(WorthQueryExecutionInstallationCommitDenial::EquivalentRebuildRequired)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryExecutionInstallationCommitDenial {
    EquivalentRebuildRequired,
    ExactSuccessorRequired,
    ForeignRuntime,
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryExecutionInstallationCommitDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::EquivalentRebuildRequired => description!(
            "query.runtime.execution_installation_commit.equivalent_rebuild_required",
            InvalidInput,
            "Execution installation commit: equivalent rebuild required.",
        ),
        Self::ExactSuccessorRequired => description!(
            "query.runtime.execution_installation_commit.exact_successor_required",
            InvalidInput,
            "Execution installation commit: exact successor required.",
        ),
        Self::ForeignRuntime => description!(
            "query.runtime.execution_installation_commit.foreign_runtime",
            Conflict,
            "Execution installation commit: foreign runtime.",
        ),
    }
});

impl std::error::Error for WorthQueryExecutionInstallationCommitDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
