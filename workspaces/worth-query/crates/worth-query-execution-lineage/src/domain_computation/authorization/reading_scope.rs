//! Scope evidence carried from the selected read into authorization issuance.
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout;
use worth_execution::ExecutionRequest;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::WorthQueryInstalledRootPath;
use worth_relational::facade::{
    identity::{EntityId, KindId},
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime},
    snapshots::SnapshotHandle,
};

pub struct ReadingScopeRequest<'borrow, 'runtime, 'phase> {
    pub execution: &'borrow ExecutionRequest<'runtime, 'phase>,
    pub runtime: &'borrow RelationalRuntime,
    pub snapshot: &'borrow SnapshotHandle,
    pub graph: &'borrow WorthQueryPrimaryGraphLayout,
    pub path: &'borrow WorthQueryInstalledRootPath,
    pub root: EntityId,
    pub root_name: &'borrow str,
    pub candidate: Option<&'borrow RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>>,
}

pub type ResolveReadingScope =
    fn(
        ReadingScopeRequest<'_, '_, '_>,
    ) -> Result<ResolvedReadingScope, WorthQueryOperationAuthorizationDenial>;

pub struct ResolvedReadingScope {
    path: WorthQueryInstalledRootPath,
    root: EntityId,
    snapshot: SnapshotHandle,
    entity: EntityId,
    kind: KindId,
}

impl ResolvedReadingScope {
    pub(crate) fn from_observation(
        path: &WorthQueryInstalledRootPath,
        root: EntityId,
        snapshot: &SnapshotHandle,
        entity: EntityId,
        kind: KindId,
    ) -> Self {
        Self {
            path: path.clone(),
            root,
            snapshot: snapshot.clone(),
            entity,
            kind,
        }
    }

    pub const fn entity(&self) -> EntityId {
        self.entity
    }

    pub const fn kind(&self) -> KindId {
        self.kind
    }

    pub(crate) fn observation(&self) -> (&WorthQueryInstalledRootPath, EntityId, &SnapshotHandle) {
        (&self.path, self.root, &self.snapshot)
    }

    pub fn matches(
        &self,
        path: &WorthQueryInstalledRootPath,
        root: EntityId,
        snapshot: &SnapshotHandle,
    ) -> bool {
        self.path == *path && self.root == root && self.snapshot == *snapshot
    }
}
