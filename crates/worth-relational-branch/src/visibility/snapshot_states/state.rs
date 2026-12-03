use crate::history::retention::VisibilitySnapshotBasis;
use std::collections::BTreeMap;

use crate::branch::root::projection::SnapshotProjectionRoot;
use crate::history::data::BranchId;
use crate::identity::data::{PartitionId, VersionId};
use crate::snapshots::data::SnapshotHandle;
use crate::storage::overlay::SnapshotPartitionPins;

use super::HistoricalVisibilityBasis;

/// Exact equivalence identity for one derived visibility state.
///
/// A global commit version is not sufficient because multiple owner branch
/// references may retain that version while selecting independently moving
/// immutable roots. Root identity is issued only by the Relational owner.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Ord, PartialOrd)]
struct ExactVisibilitySnapshotStateKey {
    /// Shared with the branch identity; order and hash are the name's.
    branch_id: std::sync::Arc<BranchId>,
    version_id: VersionId,
    root_id: u64,
    schema_commitment: [u8; 32],
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Ord, PartialOrd)]
struct HistoricalVisibilitySnapshotStateKey {
    branch_id: std::sync::Arc<BranchId>,
    version_id: VersionId,
    source_root_id: Option<u64>,
    schema_commitment: Option<[u8; 32]>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub struct VisibilitySnapshotStateKey(VisibilitySnapshotStateKeyKind);

#[derive(Clone, Debug, Eq, Hash, PartialEq, Ord, PartialOrd)]
enum VisibilitySnapshotStateKeyKind {
    Exact(ExactVisibilitySnapshotStateKey),
    Historical(HistoricalVisibilitySnapshotStateKey),
}

impl VisibilitySnapshotStateKey {
    pub fn for_selection(
        branch_id: std::sync::Arc<BranchId>,
        version_id: VersionId,
        root_id: u64,
        schema_commitment: [u8; 32],
    ) -> Self {
        Self(VisibilitySnapshotStateKeyKind::Exact(
            ExactVisibilitySnapshotStateKey {
                branch_id,
                version_id,
                root_id,
                schema_commitment,
            },
        ))
    }

    pub fn historical(basis: &HistoricalVisibilityBasis) -> Self {
        Self(VisibilitySnapshotStateKeyKind::Historical(
            HistoricalVisibilitySnapshotStateKey {
                branch_id: std::sync::Arc::clone(basis.shared_branch_id()),
                version_id: basis.version_id(),
                source_root_id: basis.source_root_id(),
                schema_commitment: basis.schema_commitment(),
            },
        ))
    }

    pub fn branch_id(&self) -> &BranchId {
        self.shared_branch_id()
    }

    /// The branch name this key shares with its clones and handles.
    pub fn shared_branch_id(&self) -> &std::sync::Arc<BranchId> {
        match &self.0 {
            VisibilitySnapshotStateKeyKind::Exact(key) => &key.branch_id,
            VisibilitySnapshotStateKeyKind::Historical(key) => &key.branch_id,
        }
    }

    pub const fn version_id(&self) -> VersionId {
        match &self.0 {
            VisibilitySnapshotStateKeyKind::Exact(key) => key.version_id,
            VisibilitySnapshotStateKeyKind::Historical(key) => key.version_id,
        }
    }
}

#[derive(Clone, Debug)]
pub enum SnapshotStateBasis {
    Exact(VisibilitySnapshotBasis),
    Historical(HistoricalVisibilityBasis),
}

impl SnapshotStateBasis {
    pub fn key(&self) -> VisibilitySnapshotStateKey {
        match self {
            Self::Exact(basis) => basis.key().clone(),
            Self::Historical(basis) => VisibilitySnapshotStateKey::historical(basis),
        }
    }

    pub fn branch_id(&self) -> &BranchId {
        match self {
            Self::Exact(basis) => basis.branch_id(),
            Self::Historical(basis) => basis.branch_id(),
        }
    }

    pub const fn version_id(&self) -> VersionId {
        match self {
            Self::Exact(basis) => basis.version_id(),
            Self::Historical(basis) => basis.version_id(),
        }
    }

    pub fn root(&self) -> Option<SnapshotProjectionRoot<'_>> {
        match self {
            Self::Exact(basis) => Some(basis.projection_root()),
            Self::Historical(basis) => basis.root(),
        }
    }

    /// The same selection with a fresh residency for one read operation.
    pub fn reading(&self) -> Self {
        match self {
            Self::Exact(basis) => Self::Exact(basis.reading()),
            Self::Historical(basis) => Self::Historical(basis.reading()),
        }
    }

    pub fn root_version(&self) -> Option<VersionId> {
        self.root().and_then(|root| root.storage_version())
    }
}

/// Derived pin set plus the exact immutable owner root it was built from.
#[derive(Debug, Clone)]
pub struct SnapshotState {
    pub handle: SnapshotHandle,
    pub basis: SnapshotStateBasis,
    pub pinned_partitions: BTreeMap<PartitionId, SnapshotPartitionPins>,
    pub pinned_entity_count: usize,
    pub pinned_relation_count: usize,
}

/// A selected state lends partitions through its basis' own read residency.
impl crate::storage::overlay::PartitionAccess for SnapshotStateBasis {
    fn get_partition(&self, id: PartitionId) -> Option<&crate::storage::overlay::PartitionState> {
        match self.probe_full_partition(id) {
            crate::storage::residency::PartitionProbe::Resident(partition) => Some(partition),
            _ => None,
        }
    }
    fn probe_full_partition(
        &self,
        id: PartitionId,
    ) -> crate::storage::residency::PartitionProbe<'_> {
        self.root()
            .map_or(crate::storage::residency::PartitionProbe::Absent, |root| {
                root.probe_full_region(id)
            })
    }
    fn demand_full_partition(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        id: PartitionId,
    ) -> Result<(), crate::storage::residency::RelationalResidencyDemandFailure> {
        self.root()
            .map_or(Ok(()), |root| root.demand_full_region_cached(execution, id))
    }
}

impl crate::storage::overlay::CurrentPartitionAccess for SnapshotStateBasis {
    fn get_current_partition(
        &self,
        id: PartitionId,
    ) -> Option<crate::storage::residency::RelationalRegionHeadView<'_>> {
        self.root()?.accepted_head_region_view(id)
    }
    fn probe_head_partition(
        &self,
        id: PartitionId,
    ) -> crate::storage::residency::PartitionHeadProbe<'_> {
        self.root().map_or(
            crate::storage::residency::PartitionHeadProbe::Absent,
            |root| root.probe_head_region(id),
        )
    }
    fn demand_head_partition(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        id: PartitionId,
    ) -> Result<(), crate::storage::residency::RelationalResidencyDemandFailure> {
        self.root()
            .map_or(Ok(()), |root| root.demand_head_region_cached(execution, id))
    }
    fn partition_ids(&self) -> Vec<PartitionId> {
        self.root()
            .map(|root| root.partition_ids_iter().collect())
            .unwrap_or_default()
    }
    fn partition_ids_iter(&self) -> Box<dyn Iterator<Item = PartitionId> + '_> {
        match self.root() {
            Some(root) => Box::new(root.partition_ids_iter()),
            None => Box::new(std::iter::empty()),
        }
    }
    fn partition_ids_with_memory(
        &self,
        memory: &mut dyn crate::storage::overlay::PartitionIdMemory,
    ) -> Result<Vec<PartitionId>, crate::storage::overlay::PartitionIdsDenial> {
        let Some(root) = self.root() else {
            return Ok(Vec::new());
        };
        crate::storage::overlay::collect_partition_ids(
            root.region_count(),
            root.partition_ids_iter(),
            memory,
        )
    }
}

impl SnapshotState {
    /// The same derived state with a fresh basis residency for one read.
    pub fn reading(&self) -> Self {
        Self {
            handle: self.handle.clone(),
            basis: self.basis.reading(),
            pinned_partitions: self.pinned_partitions.clone(),
            pinned_entity_count: self.pinned_entity_count,
            pinned_relation_count: self.pinned_relation_count,
        }
    }

    /// The same pins read through `basis`, the exact selection they were
    /// derived from, whose residency the caller already demanded.
    pub fn within(self, basis: crate::history::retention::VisibilitySnapshotBasis) -> Self {
        debug_assert_eq!(
            /* Proof: cache keys bind the exact selection, so a state resolved for a basis shares its key. */
            self.basis.key(),
            *basis.key()
        );
        Self {
            basis: SnapshotStateBasis::Exact(basis),
            ..self
        }
    }

    /// The same pins read through `basis`, the historical selection they were
    /// derived from, whose residency the caller already demanded.
    pub fn within_historical(self, basis: HistoricalVisibilityBasis) -> Self {
        debug_assert_eq!(
            /* Proof: cache keys bind the exact historical selection, so a state resolved for a basis shares its key. */
            self.basis.key(),
            VisibilitySnapshotStateKey::historical(&basis)
        );
        Self {
            basis: SnapshotStateBasis::Historical(basis),
            ..self
        }
    }
}
