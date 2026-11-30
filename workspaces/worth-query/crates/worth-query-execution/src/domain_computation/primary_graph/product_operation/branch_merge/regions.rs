//! What each side added since each merge base.
use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use worth_execution::ExecutionRequest;
use worth_relational::facade::history::{CommitId, RelationalDescriptiveTouch as Touch};
use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_relational::facade::publication::{CommitTouchRange, CommitTouchRangeOutcome};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::RecordRef;
use worth_runtime_world::facade::{
    CompositeRuntimeWorldCommit, ProductBranchObservation, RetainedCommitRange, RetainedMergeBases,
    RuntimeWorldBranchPort,
};

use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;

/// Commits one ancestry walk may read before it refuses.
const WALKED_COMMITS: NonZeroUsize = NonZeroUsize::new(65_536).unwrap();

/// The two heads, every maximal common ancestor of them, and each side's
/// commits since each ancestor.
pub(super) struct MergeRegions {
    bases: RetainedMergeBases,
    target: Vec<RetainedCommitRange>,
    source: Vec<RetainedCommitRange>,
}

impl MergeRegions {
    pub(super) fn find(
        port: &RuntimeWorldBranchPort,
        execution: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<Self, Denial> {
        let bases = port.merge_bases(execution, target, source, WALKED_COMMITS)?;
        let since = |head: &ProductBranchObservation| {
            bases
                .commits()
                .map(|base| port.exclusive_range(execution, head, base, WALKED_COMMITS))
                .collect::<Result<Vec<_>, _>>()
        };
        let (target, source) = (since(target)?, since(source)?);
        Ok(Self {
            bases,
            target,
            source,
        })
    }

    pub(super) fn bases(&self) -> impl ExactSizeIterator<Item = &CompositeRuntimeWorldCommit> {
        self.bases.commits()
    }

    pub(super) fn target(&self, base: usize) -> &RetainedCommitRange {
        &self.target[base]
    }

    pub(super) fn source(&self, base: usize) -> &RetainedCommitRange {
        &self.source[base]
    }

    /// Commits every ancestry walk read.
    pub(super) fn walked(&self) -> usize {
        self.bases.visited()
            + self
                .target
                .iter()
                .chain(&self.source)
                .map(RetainedCommitRange::visited)
                .sum::<usize>()
    }
}

/// The application records some commits touched.
#[derive(Clone, Debug, Default)]
pub(super) struct TouchedRecords {
    pub(super) entities: BTreeSet<EntityId>,
    pub(super) relations: BTreeSet<RelationId>,
}

impl TouchedRecords {
    fn note(&mut self, layout: &WorthQueryPrimaryGraphLayout, touch: &Touch) {
        let entity = |kind: KindId| layout.is_application_entity_kind(kind);
        let relation = |kind: KindId| layout.is_application_relation_kind(kind);
        match touch {
            Touch::EntityLifecycle { entity: id, kind } if entity(*kind) => {
                self.entities.insert(*id);
            }
            Touch::RelationLifecycle { relation: id, kind } if relation(*kind) => {
                self.relations.insert(*id);
            }
            Touch::RelationMembership {
                relation: id, kind, ..
            } if relation(*kind) => {
                self.relations.insert(*id);
            }
            Touch::FieldRevision { record, kind, .. } => match record {
                RecordRef::Entity(id) if entity(*kind) => {
                    self.entities.insert(*id);
                }
                RecordRef::Relation(id) if relation(*kind) => {
                    self.relations.insert(*id);
                }
                RecordRef::Entity(_) | RecordRef::Relation(_) => {}
            },
            Touch::EntityLifecycle { .. }
            | Touch::RelationLifecycle { .. }
            | Touch::RelationMembership { .. }
            | Touch::AspectRevision { .. }
            | Touch::AdjacencyRevision { .. }
            | Touch::IndexMembership { .. }
            | Touch::IndexDefinition { .. } => {}
        }
    }

    pub(super) fn len(&self) -> usize {
        self.entities.len() + self.relations.len()
    }

    pub(super) fn extend(&mut self, other: &Self) {
        self.entities.extend(&other.entities);
        self.relations.extend(&other.relations);
    }
}

/// The records each commit of a range touched, in the range's order.
///
/// Complexity: O(touches of the range).
pub(super) fn touched_by_commit(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    layout: &WorthQueryPrimaryGraphLayout,
    range: &RetainedCommitRange,
) -> Result<Vec<TouchedRecords>, Denial> {
    range
        .commits()
        .iter()
        .map(|commit| {
            let mut touched = TouchedRecords::default();
            let (after, through) = (
                relational_commit(commit.mainline()),
                relational_commit(commit.commit()),
            );
            let (Some(after), Some(through)) = (after, through) else {
                return Err(Denial::HistoryUnavailable);
            };
            let mut derived = false;
            let read = runtime.publication().commit_touches().read_span(
                execution,
                CommitTouchRange {
                    after,
                    through,
                    maximum_commits: WALKED_COMMITS.get(),
                },
                &mut |read| {
                    derived |= read.publishes_derived_output;
                    for touch in read.touches {
                        touched.note(layout, touch);
                    }
                },
            )?;
            match read {
                _ if derived => Err(Denial::DerivedOutputMergeNotYetAdmitted),
                CommitTouchRangeOutcome::Whole => Ok(touched),
                CommitTouchRangeOutcome::Unretained => Err(Denial::HistoryUnavailable),
            }
        })
        .collect()
}

fn relational_commit(commit: &CompositeRuntimeWorldCommit) -> Option<CommitId> {
    commit.basis().relational_basis().observation().commit_id()
}
