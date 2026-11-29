use std::sync::{Arc, Mutex};

use worth_relational::facade::change_source::RelationalRuntimeHandle;
use worth_relational::facade::identity::PartitionId;
use worth_relational::facade::runtime::RelationalRuntime;

mod basis_retirement;
mod branch_basis;
pub use basis_retirement::{
    RelationalBridgeBasisRetirementDenial, RelationalBridgeBasisRetirementProgress,
};
#[cfg(test)]
pub(in crate::relational_source) use branch_head_bindings::assert_wrapped_successor_survives_abandonment;
#[cfg(test)]
pub(in crate::relational_source) use observation_bindings::{
    assert_observation_busy_and_indexes, assert_observation_index_refusals,
};
mod async_currency;
mod branch_head_bindings;
mod branch_heads;
pub(crate) use async_currency::AdmittedRelationalAsyncBasis;
pub use async_currency::BridgeAsyncBasisCurrencyOutcome;
mod canonical_subscription;
mod committed_patches;
mod lock_observation;
mod observation_bindings;
mod pinned_commit;
mod retained_entity_projection;
mod retained_snapshot;
mod retirement;
mod selected_commit_resolution;
mod snapshot_reads;
mod source_adapter;
mod source_profile;
pub use retirement::RetiredRuntimeBridgeRelationalSource;

pub use branch_head_bindings::{
    RelationalBridgeBranchHeadLease, RelationalBridgeBranchHeadReleaseReceipt,
    RelationalBridgeBranchHeadRetirement, RetiredRelationalBridgeBranchHead,
};
pub use canonical_subscription::{
    PendingRelationalBridgeCanonicalSubscription, RelationalBridgeCanonicalSubscription,
    RetiredRelationalBridgeCanonicalSubscription,
};
pub use observation_bindings::{
    RelationalBridgeObservationLease, RelationalBridgeObservationReleaseReceipt,
    RelationalBridgeObservationRetirement, RetiredRelationalBridgeObservation,
};
pub(in crate::relational_source) use observation_bindings::{
    RelationalBridgeSelectedCommitObservation, RelationalBridgeSelectedObservation,
};
pub use retained_snapshot::{
    RelationalBridgeRetainedSnapshot, RelationalBridgeRetainedSnapshotRetirement,
    RelationalBridgeRetainedSnapshotRetirementDenial,
    RelationalBridgeRetainedSnapshotRetirementProgress, RetiredRelationalBridgeRetainedSnapshot,
};

#[derive(Debug, Clone)]
pub struct RuntimeBridgeRelationalSource {
    runtime: RelationalRuntimeHandle,
    observation_bindings: Arc<observation_bindings::RelationalBridgeObservationBindings>,
    branch_head_bindings: Arc<branch_head_bindings::RelationalBridgeBranchHeadBindings>,
    graph_role: Arc<str>,
    partition: Option<RelationalBridgePartitionBinding>,
    selection_work: Arc<selected_commit_resolution::SourceSelectionWork>,
}

#[derive(Debug, Clone)]
struct RelationalBridgePartitionBinding {
    relational: PartitionId,
    truth: worth_foundational::facade::TruthPartitionRole,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalBridgeSourceConfigurationError {
    InvalidGraphRole,
}

impl RuntimeBridgeRelationalSource {
    /// Closed Query attachment borrows this source's authentic existing handle.
    /// Runtime/profile equality cannot construct a replacement source binding.
    pub fn query_runtime_handle(&self) -> RelationalRuntimeHandle {
        self.runtime.clone()
    }

    pub fn for_graph_role(
        runtime: Arc<RelationalRuntime>,
        graph_role: impl Into<Arc<str>>,
    ) -> Result<Self, RelationalBridgeSourceConfigurationError> {
        let graph_role = graph_role.into();
        validate_graph_role(&graph_role)?;
        let runtime = RelationalRuntimeHandle::immutable(runtime);
        let observation_bindings = observation_bindings::RelationalBridgeObservationBindings::new(
            runtime.runtime_instance_id(),
        );
        Ok(Self {
            runtime,
            observation_bindings,
            branch_head_bindings: branch_head_bindings::RelationalBridgeBranchHeadBindings::new(),
            graph_role,
            partition: None,
            selection_work: Arc::default(),
        })
    }

    pub fn for_shared_graph_role(
        runtime: Arc<Mutex<RelationalRuntime>>,
        graph_role: impl Into<Arc<str>>,
    ) -> Result<Self, RelationalBridgeSourceConfigurationError> {
        let graph_role = graph_role.into();
        validate_graph_role(&graph_role)?;
        let runtime = RelationalRuntimeHandle::shared(runtime);
        let observation_bindings = observation_bindings::RelationalBridgeObservationBindings::new(
            runtime.runtime_instance_id(),
        );
        Ok(Self {
            runtime,
            observation_bindings,
            branch_head_bindings: branch_head_bindings::RelationalBridgeBranchHeadBindings::new(),
            graph_role,
            partition: None,
            selection_work: Arc::default(),
        })
    }

    pub fn for_shared_graph_partition(
        runtime: Arc<Mutex<RelationalRuntime>>,
        graph_role: impl Into<Arc<str>>,
        relational_partition: PartitionId,
        truth_partition: worth_foundational::facade::TruthPartitionRole,
    ) -> Result<Self, RelationalBridgeSourceConfigurationError> {
        let mut source = Self::for_shared_graph_role(runtime, graph_role)?;
        source.partition = Some(RelationalBridgePartitionBinding {
            relational: relational_partition,
            truth: truth_partition,
        });
        Ok(source)
    }

    pub fn for_graph_partition(
        runtime: Arc<RelationalRuntime>,
        graph_role: impl Into<Arc<str>>,
        relational_partition: PartitionId,
        truth_partition: worth_foundational::facade::TruthPartitionRole,
    ) -> Result<Self, RelationalBridgeSourceConfigurationError> {
        let mut source = Self::for_graph_role(runtime, graph_role)?;
        source.partition = Some(RelationalBridgePartitionBinding {
            relational: relational_partition,
            truth: truth_partition,
        });
        Ok(source)
    }

    /// Binds a partition on an already-owned source, keeping its runtime handle
    /// and registries. No native owner acquisition or new runtime custody occurs.
    pub fn with_graph_partition(
        mut self,
        graph_role: impl Into<Arc<str>>,
        relational_partition: PartitionId,
        truth_partition: worth_foundational::facade::TruthPartitionRole,
    ) -> Result<Self, RelationalBridgeSourceConfigurationError> {
        let graph_role = graph_role.into();
        validate_graph_role(&graph_role)?;
        self.graph_role = graph_role;
        self.partition = Some(RelationalBridgePartitionBinding {
            relational: relational_partition,
            truth: truth_partition,
        });
        Ok(self)
    }

    fn admits_relational_partition(&self, partition_id: u32) -> bool {
        self.partition
            .as_ref()
            .is_none_or(|partition| partition.relational.as_u32() == partition_id)
    }
}

fn validate_graph_role(
    graph_role: &Arc<str>,
) -> Result<(), RelationalBridgeSourceConfigurationError> {
    if graph_role.trim().is_empty() || graph_role.trim() != graph_role.as_ref() {
        Err(RelationalBridgeSourceConfigurationError::InvalidGraphRole)
    } else {
        Ok(())
    }
}

mod publication_result;

#[cfg(test)]
mod partition_binding_tests;

impl RuntimeBridgeRelationalSource {
    pub(crate) fn with_commit_touches<T>(
        &self,
        observe: impl FnOnce(worth_relational::facade::publication::CommitTouchFeed<'_>) -> T,
    ) -> T {
        self.runtime
            .with_runtime(|runtime| observe(runtime.publication().commit_touches()))
    }
}
