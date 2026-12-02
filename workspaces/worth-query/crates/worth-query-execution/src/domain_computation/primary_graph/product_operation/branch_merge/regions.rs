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

use super::derived_touches::{DerivedRecords, DerivedTouches};
use super::disclosure::Projection;
use super::emergency_elevation::ElevationKinds;
use super::records::CommitRecords;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::{
    PrimaryGraphKindOwner as Owner, WorthQueryPrimaryGraphLayout,
};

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

/// The records some commits touched, by who decides how they merge.
#[derive(Clone, Debug, Default)]
pub(super) struct TouchedRecords {
    pub(super) emergency_elevation: bool,
    pub(super) entities: BTreeSet<EntityId>,
    pub(super) relations: BTreeSet<RelationId>,
    pub(super) workflow_entities: BTreeSet<EntityId>,
    pub(super) workflow_relations: BTreeSet<RelationId>,
    /// Some commit recorded an outbound effect it sent.
    pub(super) sends_external_effect: bool,
    pub(super) holds_committed_aftermath: bool,
    /// What producers derived, and no author wrote.
    pub(super) derived: DerivedRecords,
}

/// One record a touch is of.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum TouchedRecord {
    Entity(EntityId, KindId),
    Relation(RelationId, KindId),
}

impl TouchedRecord {
    /// `None` is a touch of what a commit recomputes, and of no record: a
    /// record's aspect, adjacency and index entries move with its own touches.
    pub(super) fn of(touch: &Touch) -> Option<Self> {
        match touch {
            Touch::EntityLifecycle { entity, kind } => Some(Self::Entity(*entity, *kind)),
            Touch::RelationLifecycle { relation, kind }
            | Touch::RelationMembership { relation, kind, .. } => {
                Some(Self::Relation(*relation, *kind))
            }
            Touch::FieldRevision { record, kind, .. } => Some(match record {
                RecordRef::Entity(entity) => Self::Entity(*entity, *kind),
                RecordRef::Relation(relation) => Self::Relation(*relation, *kind),
            }),
            Touch::AspectRevision { .. }
            | Touch::AdjacencyRevision { .. }
            | Touch::IndexMembership { .. }
            | Touch::IndexDefinition { .. } => None,
        }
    }

    /// Who decides how the record merges. No kind goes undecided.
    pub(super) fn record_ref(self) -> RecordRef {
        match self {
            Self::Entity(id, _) => RecordRef::Entity(id),
            Self::Relation(id, _) => RecordRef::Relation(id),
        }
    }

    pub(super) fn owner(self, layout: &WorthQueryPrimaryGraphLayout) -> Result<Owner, Denial> {
        let (owner, kind) = match self {
            Self::Entity(_, kind) => (layout.entity_kind_owner(kind), kind),
            Self::Relation(_, kind) => (layout.relation_kind_owner(kind), kind),
        };
        owner.ok_or(Denial::RecordKindUnowned { kind: kind.0 })
    }
}

impl TouchedRecords {
    pub(super) fn note(
        &mut self,
        layout: &WorthQueryPrimaryGraphLayout,
        record: TouchedRecord,
        shown: bool,
        emergency: bool,
    ) -> Result<(), Denial> {
        self.emergency_elevation |= emergency;
        if !shown {
            return Ok(());
        }
        match (record.owner(layout)?, record) {
            (Owner::Application | Owner::Naming, TouchedRecord::Entity(id, _)) => {
                self.entities.insert(id);
            }
            (Owner::Application | Owner::Naming, TouchedRecord::Relation(id, _)) => {
                self.relations.insert(id);
            }
            (Owner::Workflow, TouchedRecord::Entity(id, _)) => {
                self.workflow_entities.insert(id);
            }
            (Owner::Workflow, TouchedRecord::Relation(id, _)) => {
                self.workflow_relations.insert(id);
            }
            (Owner::BranchCustody, TouchedRecord::Entity(_, kind))
                if layout.sends_external_effect(kind) =>
            {
                self.sends_external_effect = true;
            }
            (Owner::BranchCustody, TouchedRecord::Entity(_, kind))
                if layout.holds_committed_aftermath(kind) =>
            {
                self.holds_committed_aftermath = true;
            }
            // The merge's own commit recomputes the one. The other is the branch's
            // that holds it, and no other's.
            (Owner::RecomputedIndex | Owner::BranchCustody, _) => {}
        }
        Ok(())
    }

    pub(super) fn len(&self) -> usize {
        self.entities.len()
            + self.relations.len()
            + self.workflow_entities.len()
            + self.workflow_relations.len()
    }

    /// Whether any record of the application is touched.
    fn touches_application(&self) -> bool {
        !self.entities.is_empty() || !self.relations.is_empty()
    }

    pub(super) fn touches_workflows(&self) -> bool {
        !self.workflow_entities.is_empty() || !self.workflow_relations.is_empty()
    }

    pub(super) fn extend(&mut self, other: &Self) {
        self.emergency_elevation |= other.emergency_elevation;
        self.entities.extend(&other.entities);
        self.relations.extend(&other.relations);
        self.workflow_entities.extend(&other.workflow_entities);
        self.workflow_relations.extend(&other.workflow_relations);
        self.sends_external_effect |= other.sends_external_effect;
        self.holds_committed_aftermath |= other.holds_committed_aftermath;
        self.derived.extend(&other.derived);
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
    pub(super) elevation: &'a ElevationKinds,
    pub(super) guard_transfer: bool,
    pub(super) derived: DerivedTouches<'a>,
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
        let (mut touched, mut coupled) = (TouchedRecords::default(), TouchedRecords::default());
        let (mut dependent, mut families) = (TouchedRecords::default(), BTreeSet::new());
        let mut refused = None;
        let mut shared = BTreeMap::<TouchedRecord, bool>::new();
        let feed = self.runtime.publication().commit_touches();
        let read = feed.read_span(self.execution, range, &mut |read| {
            let aside = self.shown.is_whole() && self.derived.sets_aside(read.produced);
            // A caller shown part of the product never learns which commits a
            // producer wrote alone: every output member is set aside alike.
            let members = !self.shown.is_whole() && self.derived.sets_aside_members();
            for touch in read.touches {
                let Some(record) = TouchedRecord::of(touch) else {
                    continue;
                };
                if members && read.derived_records.contains(&record.record_ref()) {
                    continue;
                }
                let shown = self.shown.shows_touch(touch)
                    && match record {
                        TouchedRecord::Entity(id, kind) => self.shown.shows_record(kind, id),
                        TouchedRecord::Relation(..) => true,
                    };
                if !shown && !self.guard_transfer {
                    continue;
                }
                let classified = if self.shown.is_whole() && !self.guard_transfer {
                    Some(false)
                } else {
                    match record {
                        TouchedRecord::Entity(_, kind) => self.elevation.entity_by_kind(kind),
                        TouchedRecord::Relation(_, kind) => self.elevation.relation_by_kind(kind),
                    }
                };
                let emergency = if let Some(emergency) = classified {
                    emergency
                } else {
                    *shared.entry(record).or_default() |= read.publishes_derived_output;
                    continue;
                };
                let visible = shown && (self.shown.is_whole() || !emergency);
                if read.settlement_coupled && self.shown.is_whole() && !emergency {
                    let noted = touched.note_settlement_coupled(
                        self.layout,
                        self.derived,
                        read.derived_origins,
                        record,
                        visible,
                        &mut dependent,
                        &mut families,
                    );
                    refused = refused.take().or(noted.err());
                    continue;
                }
                if let (Some(produced), true, false) = (read.produced, aside, emergency) {
                    let noted = touched.set_aside(self.layout, record, produced);
                    refused = refused.take().or(noted.err());
                    continue;
                }
                let mut noted = touched.note(self.layout, record, visible, emergency);
                if read.publishes_derived_output {
                    let held = match read.produced {
                        Some(meaning) => {
                            families.insert(meaning.family.clone());
                            &mut dependent
                        }
                        None => &mut coupled,
                    };
                    noted = noted.and(held.note(self.layout, record, visible, emergency));
                }
                refused = refused.take().or(noted.err());
            }
        })?;
        self.classify_shared(one, shared, (&mut touched, &mut coupled))?;
        match (read, refused) {
            // Whether a commit derived anything depends on all it changed, so
            // only a caller shown the whole product is told. One that derived no
            // record of the application left nothing to merge.
            _ if coupled.touches_application() && self.shown.is_whole() => {
                Err(Denial::DerivedOutputMergeNotYetAdmitted)
            }
            _ if dependent.touches_application() && self.shown.is_whole() => {
                Err(self.derived.refusal(families.first()))
            }
            (_, Some(refused)) => Err(refused),
            (CommitTouchRangeOutcome::Whole, None) => Ok(touched),
            (CommitTouchRangeOutcome::Unretained, None) => Err(Denial::HistoryUnavailable),
        }
    }

    fn classify_shared(
        &self,
        one: &RetainedRangeCommit,
        shared: BTreeMap<TouchedRecord, bool>,
        (touched, derived): (&mut TouchedRecords, &mut TouchedRecords),
    ) -> Result<(), Denial> {
        if shared.is_empty() {
            return Ok(());
        }
        // A create is visible only after its edge, a removal only before it.
        // Checking both also catches edits to the discriminator itself.
        let open = |commit: &CompositeRuntimeWorldCommit| {
            CommitRecords::open(
                self.runtime,
                self.execution,
                self.shown,
                self.elevation,
                commit.basis().relational_basis(),
            )
        };
        let (before, after) = (open(one.mainline())?, open(one.commit())?);
        for (record, publishes_derived) in shared {
            let matches = |at: &CommitRecords<'_>| match record {
                TouchedRecord::Entity(id, _) => at.is_elevation_entity(id),
                TouchedRecord::Relation(id, _) => at.is_elevation_relation(id),
            };
            let emergency = matches(&before)? || matches(&after)?;
            let visible = self.shown.is_whole() || !emergency;
            touched.note(self.layout, record, visible, emergency)?;
            if publishes_derived {
                derived.note(self.layout, record, visible, emergency)?;
            }
        }
        Ok(())
    }
}

fn relational_commit(commit: &CompositeRuntimeWorldCommit) -> Option<CommitId> {
    commit.basis().relational_basis().observation().commit_id()
}
