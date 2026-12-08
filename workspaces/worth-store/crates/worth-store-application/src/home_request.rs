use std::path::{Path, PathBuf};

use worth_relational::facade::runtime::RelationalRuntimeDefinition;

/// Declared owner construction inputs. A descriptive binding or a raw digest
/// cannot stand in for Query's installed-schema/closed-roster admission.
pub struct ApplicationHomeRequest {
    pub(crate) location: PathBuf,
    pub(crate) relational: RelationalRuntimeDefinition,
    pub(crate) binding: worth_foundational::facade::InstalledApplicationHomeBinding,
    pub(crate) build: worth_foundational::facade::ApplicationBuildIdentity,
    pub(crate) opening_observation: crate::ApplicationHomeOpeningObservation,
    pub(crate) predecessor: Option<HomeTransitionPredecessorInput>,
    pub(crate) commit_durability: worth_store::physical_runtime::StoreCommitDurability,
    pub(crate) storage_budget: worth_store::physical_runtime::StorageBudgetEnvelope,
    pub(crate) wal_group_commit_policy: crate::WalGroupCommitPolicy,
    #[cfg(feature = "certification-test-authority")]
    pub(crate) controls: crate::home_controls_for_test::HomeControlsForTest,
}

impl ApplicationHomeRequest {
    pub fn new(
        location: PathBuf,
        relational: RelationalRuntimeDefinition,
        binding: worth_foundational::facade::InstalledApplicationHomeBinding,
        build: worth_foundational::facade::ApplicationBuildIdentity,
    ) -> Self {
        Self {
            location,
            relational,
            binding,
            build,
            opening_observation: Default::default(),
            predecessor: None,
            commit_durability: Default::default(),
            storage_budget: Default::default(),
            wal_group_commit_policy: Default::default(),
            #[cfg(feature = "certification-test-authority")]
            controls: Default::default(),
        }
    }

    pub fn location(&self) -> &Path {
        &self.location
    }

    /// Declares how strongly the Home's Store acknowledges each commit;
    /// [`StoreCommitDurability::StrictFullSync`](worth_store::physical_runtime::StoreCommitDurability)
    /// unless set.
    pub fn with_commit_durability(
        mut self,
        durability: worth_store::physical_runtime::StoreCommitDurability,
    ) -> Self {
        self.commit_durability = durability;
        self
    }

    /// Sets the bundle count, byte budget and leader linger for WAL cohorts.
    pub fn with_wal_group_commit_policy(mut self, policy: crate::WalGroupCommitPolicy) -> Self {
        self.wal_group_commit_policy = policy;
        self
    }

    /// Sets the validated physical storage budget for this Directory Home.
    pub fn with_storage_budget(
        mut self,
        budget: worth_store::physical_runtime::StorageBudgetEnvelope,
    ) -> Self {
        self.storage_budget = budget;
        self
    }

    /// Supply the compiled predecessor admitted by Query for transition planning.
    /// This does not authorize a migration effect or change the recorded binding.
    pub fn with_program_transition_predecessor(
        mut self,
        relational: RelationalRuntimeDefinition,
        binding: worth_foundational::facade::InstalledApplicationHomeBinding,
    ) -> Self {
        self.predecessor = Some(HomeTransitionPredecessorInput {
            relational,
            binding,
        });
        self
    }
}

pub(crate) struct HomeTransitionPredecessorInput {
    pub(crate) relational: RelationalRuntimeDefinition,
    pub(crate) binding: worth_foundational::facade::InstalledApplicationHomeBinding,
}

impl std::fmt::Debug for ApplicationHomeRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ApplicationHomeRequest")
            .field("location", &self.location)
            .field("relational", &self.relational)
            .field("binding", &self.binding)
            .field("build", &self.build)
            .finish_non_exhaustive()
    }
}
