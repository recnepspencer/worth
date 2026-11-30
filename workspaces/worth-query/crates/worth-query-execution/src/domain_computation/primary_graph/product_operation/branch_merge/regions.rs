//! What each side added since each merge base, and what each commit touched.
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use worth_execution::ExecutionRequest;
use worth_relational::facade::history::{CommitId, RelationalDescriptiveTouch as Touch};
use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_relational::facade::publication::{CommitTouchRange, CommitTouchRangeOutcome};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::RecordRef;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, CompositeRuntimeWorldCommit, ProductBranchObservation,
    RetainedCommitRange, RetainedMergeBases, RetainedRangeCommit, RuntimeWorldBranchPort,
};

use super::disclosure::Projection;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;

/// Commits one ancestry walk may read before it refuses.
pub(super) const WALKED_COMMITS: NonZeroUsize = NonZeroUsize::new(65_536).unwrap();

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

    /// What the target did since each base.
    pub(super) fn target_ranges(&self) -> &[RetainedCommitRange] {
        &self.target
    }

    pub(super) fn source_ranges(&self) -> &[RetainedCommitRange] {
        &self.source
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
    fn note(&mut self, layout: &WorthQueryPrimaryGraphLayout, shown: &Projection, touch: &Touch) {
        if !shown.shows_touch(touch) {
            return;
        }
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

/// The records each commit touched, each commit read once.
#[derive(Debug, Default)]
pub(super) struct CommitTouches(BTreeMap<CompositeCommitIdentity, TouchedRecords>);

/// What reading a commit's touches takes.
#[derive(Clone, Copy)]
pub(super) struct TouchReader<'a> {
    pub(super) runtime: &'a RelationalRuntime,
    pub(super) execution: &'a ExecutionRequest<'a, 'a>,
    pub(super) layout: &'a WorthQueryPrimaryGraphLayout,
    pub(super) shown: &'a Projection,
}

impl CommitTouches {
    /// The records the range's commits touched. Its events' origins are read
    /// with them, wherever they lie.
    ///
    /// Complexity: O(touches of the range).
    pub(super) fn read(
        &mut self,
        reader: TouchReader<'_>,
        range: &RetainedCommitRange,
    ) -> Result<TouchedRecords, Denial> {
        let mut whole = TouchedRecords::default();
        for one in range.commits().iter().chain(range.origins()) {
            let identity = *one.commit().identity();
            if !self.0.contains_key(&identity) {
                self.0.insert(identity, reader.touched(one)?);
            }
        }
        for one in range.commits() {
            whole.extend(self.of(one));
        }
        Ok(whole)
    }

    pub(super) fn of(&self, one: &RetainedRangeCommit) -> &TouchedRecords {
        let touched = self.0.get(one.commit().identity());
        touched.expect("every range a draft follows was read")
    }
}

impl TouchReader<'_> {
    fn touched(&self, one: &RetainedRangeCommit) -> Result<TouchedRecords, Denial> {
        let ends = (
            relational_commit(one.mainline()),
            relational_commit(one.commit()),
        );
        let (Some(after), Some(through)) = ends else {
            return Err(Denial::HistoryUnavailable);
        };
        let range = CommitTouchRange {
            after,
            through,
            maximum_commits: WALKED_COMMITS.get(),
        };
        let mut touched = TouchedRecords::default();
        let mut derived = false;
        let feed = self.runtime.publication().commit_touches();
        let read = feed.read_span(self.execution, range, &mut |read| {
            derived |= read.publishes_derived_output;
            for touch in read.touches {
                touched.note(self.layout, self.shown, touch);
            }
        })?;
        match read {
            // Whether a commit derived anything depends on all it changed, so
            // only a caller shown the whole product is told.
            _ if derived && self.shown.is_whole() => Err(Denial::DerivedOutputMergeNotYetAdmitted),
            CommitTouchRangeOutcome::Whole => Ok(touched),
            CommitTouchRangeOutcome::Unretained => Err(Denial::HistoryUnavailable),
        }
    }
}

fn relational_commit(commit: &CompositeRuntimeWorldCommit) -> Option<CommitId> {
    commit.basis().relational_basis().observation().commit_id()
}
