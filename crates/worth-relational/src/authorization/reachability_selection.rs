//! Select the maintained reachability closures and path materializations an
//! authorization read names,
//! at the read's exact snapshot.
//!
//! Selection pins the exact generation through the ordinary pinned-read door,
//! so cold residency, branches and historical snapshots resolve as every
//! other derived index does. An index that is not installed, is not a
//! closure, or has no generation at the snapshot is left out: its steps walk
//! their relation live and reach the same set.
use worth_relational_mutation::internal_port::authorization::reachability_index::RelationalAuthorizationReachabilitySelection;

use super::{
    RelationalAuthorizationDependencyDenial, RelationalAuthorizationObservationPlan,
    RelationalAuthorizationReachabilityIndexes, RelationalAuthorizationSubjectReachPlan,
};
use crate::facade::runtime::RelationalPinnedReadAdmissionDenial as Pin;
use crate::indexes::data::{DerivedIndexId, DerivedIndexKind};
use crate::runtime::RelationalRuntime;
use crate::snapshots::data::SnapshotHandle;

impl RelationalRuntime {
    pub(super) fn select_reachability_closures(
        &self,
        snapshot: &SnapshotHandle,
        indexes: impl IntoIterator<Item = DerivedIndexId>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationReachabilityIndexes, Pin> {
        let mut installed: Vec<DerivedIndexId> = indexes
            .into_iter()
            .filter(|index| {
                self.indexes.definition(*index).is_some_and(|definition| {
                    matches!(
                        definition.kind,
                        DerivedIndexKind::RelationReachability { .. }
                            | DerivedIndexKind::AuthorizationPathMaterialization(_)
                    )
                })
            })
            .collect();
        installed.sort_unstable();
        installed.dedup();
        let mut selected = RelationalAuthorizationReachabilityIndexes::default();
        if installed.is_empty() {
            return Ok(selected);
        }
        let pin = self
            .read_truth()
            .pin_read_capability(snapshot, &installed, execution)?;
        for index in installed {
            if let Some((kind, generation)) = pin.reachability_generation(index) {
                selected.select(index, kind, generation);
            }
        }
        Ok(selected)
    }
}

/// One declared closure's state at a snapshot: the pairs it holds and, while
/// its graph exceeds the declared capacity, the limit it exceeds (its readers
/// then walk the relation live).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelationalReachabilityIndexState {
    pub index: DerivedIndexId,
    pub pairs: u64,
    pub over_budget: Option<crate::indexes::data::ReachabilityOverBudget>,
}

impl RelationalRuntime {
    /// The state of each closure in `indexes` that has a generation at
    /// `snapshot`, in index order. Indexes that are not closures are left out.
    pub fn reachability_index_states(
        &self,
        snapshot: &SnapshotHandle,
        indexes: impl IntoIterator<Item = DerivedIndexId>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Vec<RelationalReachabilityIndexState>, Pin> {
        Ok(self
            .select_reachability_closures(snapshot, indexes, execution)?
            .closure_states()
            .into_iter()
            .map(
                |(index, pairs, over_budget)| RelationalReachabilityIndexState {
                    index,
                    pairs,
                    over_budget,
                },
            )
            .collect())
    }
}

pub(super) fn plan_indexes(
    plan: &RelationalAuthorizationObservationPlan,
) -> impl Iterator<Item = DerivedIndexId> + '_ {
    plan.paths().iter().flat_map(path_indexes)
}

/// The closures a path's steps name, and the materialization it names.
fn path_indexes(
    path: &super::RelationalAuthorizationPathPlan,
) -> impl Iterator<Item = DerivedIndexId> + '_ {
    path.traversals()
        .iter()
        .filter_map(|traversal| traversal.reachability_index())
        .chain(path.materialization())
}

pub(super) fn reach_plan_indexes(
    plan: &RelationalAuthorizationSubjectReachPlan,
) -> impl Iterator<Item = DerivedIndexId> + '_ {
    plan.allow_paths()
        .iter()
        .chain(plan.deny_paths())
        .flat_map(path_indexes)
}

impl RelationalAuthorizationReachabilitySelection for RelationalRuntime {
    fn select_reachability_indexes(
        &self,
        snapshot: &SnapshotHandle,
        indexes: &[DerivedIndexId],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationReachabilityIndexes, RelationalAuthorizationDependencyDenial>
    {
        self.select_reachability_closures(snapshot, indexes.iter().copied(), execution)
            .map_err(|denial| match denial {
                Pin::SnapshotUnavailable => {
                    RelationalAuthorizationDependencyDenial::SnapshotUnavailable
                }
                Pin::IndexNotInstalled(_) => {
                    RelationalAuthorizationDependencyDenial::DependencyUnavailable
                }
                Pin::Request(cause) => RelationalAuthorizationDependencyDenial::Execution(cause),
            })
    }
}
