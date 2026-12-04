//! Logical aggregate custody for an actual applied business revision.
use super::projection::AggregateProjection;
use std::sync::Arc;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_contracts::internal_port::identity::data::primitives::VersionId;

#[derive(Clone)]
pub struct AggregateCandidateRead {
    pub(super) projection: Arc<AggregateProjection>,
    pub(super) before:
        worth_relational_contracts::internal_port::ThreadSafeArc<RelationalBranchRoot>,
    pub(super) before_version: VersionId,
    pub(super) has_entity_deletions: bool,
}
impl AggregateCandidateRead {
    pub(super) fn new(
        projection: Arc<AggregateProjection>,
        before: Arc<RelationalBranchRoot>,
        before_version: VersionId,
        has_entity_deletions: bool,
    ) -> Self {
        Self {
            projection,
            before: before.into(),
            before_version,
            has_entity_deletions,
        }
    }
}
impl std::fmt::Debug for AggregateCandidateRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AggregateCandidateRead")
            .field("before", &self.before.id())
            .finish_non_exhaustive()
    }
}
