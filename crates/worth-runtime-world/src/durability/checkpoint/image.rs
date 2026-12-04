//! Dense meaning tables retain every original open and historical occurrence.
use super::WorldCheckpointCoverage;
mod movement_sources;
mod reference_policy;
mod root_selection;
use crate::durability::readmission::CollectedWorldHistoryStep;
use crate::durability::readmission::{
    AdmittedWorldBranchRetirement, AdmittedWorldCreationIntent, AdmittedWorldCreationRelease,
    AdmittedWorldHistoryRetirement, CollectedWorldOccurrence, RecordedWorldBranchCreated,
};
use crate::durability::{
    AdmittedWorldDisposition, AdmittedWorldOccurrence, AdmittedWorldOpenAttempt,
    DecodedWorldRecord, DurableWorldHead, WorldDurableHomeBinding, WorldIdentityFrontiers,
    WorldMovementRole, WorldReadmissionDenial as Denial, WorldRecord,
};
use std::{cmp::Ordering, sync::Arc};
use worth_execution::ExecutionOrderedMap;
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableCompositePublicationAttemptIdentity,
    DurableProductBranchIdentity, DurableProductBranchIncarnation,
    DurableProductReferenceGeneration,
};

#[derive(Clone, Copy, Debug)]
pub(crate) struct WorldOwnerRecordLocation {
    pub(crate) position: u64,
    pub(crate) digest: [u8; 32],
}
/// Comparing this immutable key borrows the actual funded branch text.
#[derive(Clone, Debug)]
pub(crate) struct WorldBranchImageKey {
    record: Arc<DecodedWorldRecord>,
    pub(crate) position: u64,
    pub(crate) digest: [u8; 32],
}
impl WorldBranchImageKey {
    pub(crate) fn new(record: Arc<DecodedWorldRecord>, position: u64, digest: [u8; 32]) -> Self {
        Self {
            record,
            position,
            digest,
        }
    }
    pub(crate) fn record(&self) -> &Arc<DecodedWorldRecord> {
        &self.record
    }
    pub(crate) fn branch(&self) -> &DurableProductBranchIdentity {
        branch_fields(&self.record).0
    }
}
impl PartialEq for WorldBranchImageKey {
    fn eq(&self, other: &Self) -> bool {
        self.branch() == other.branch()
    }
}
impl Eq for WorldBranchImageKey {}
impl PartialOrd for WorldBranchImageKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for WorldBranchImageKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.branch().cmp(other.branch())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct WorldImageHead {
    record: Arc<DecodedWorldRecord>,
    generation: DurableProductReferenceGeneration,
    origin_position: u64,
    event_position: u64,
}
impl WorldImageHead {
    pub(crate) fn branch(record: Arc<DecodedWorldRecord>, origin_position: u64) -> Self {
        let generation = match &record.record {
            WorldRecord::Branch { head, .. } => head.generation,
            WorldRecord::BranchCreated(created) => created.intent.destination.generation,
            WorldRecord::Owner { .. }
            | WorldRecord::OpenAttempt(_)
            | WorldRecord::PlannedSignalLeg(_)
            | WorldRecord::Occurrence { .. }
            | WorldRecord::Released { .. }
            | WorldRecord::Continued { .. }
            | WorldRecord::CreationIntent(_)
            | WorldRecord::CreationReleased { .. }
            | WorldRecord::BranchClosed { .. }
            | WorldRecord::RootAdopted { .. }
            | WorldRecord::Navigated(_)
            | WorldRecord::ReferencePolicy(_)
            | WorldRecord::HistoryRetired { .. } => unreachable!("branch origin"),
        };
        Self {
            record,
            generation,
            origin_position,
            event_position: origin_position,
        }
    }
    pub(crate) fn occurrence(
        record: Arc<DecodedWorldRecord>,
        origin_position: u64,
        event_position: u64,
    ) -> Result<Self, Denial> {
        let WorldRecord::OpenAttempt(open) = &record.record else {
            unreachable!("occurrence head")
        };
        let next = open
            .expected
            .generation
            .get()
            .checked_add(1)
            .ok_or(Denial::BranchLineage)?;
        Ok(Self {
            record,
            generation: DurableProductReferenceGeneration::from_recorded(next),
            origin_position,
            event_position,
        })
    }
    /// A workspace step's head: the selected commit at the next generation.
    pub(crate) fn navigated(
        record: Arc<DecodedWorldRecord>,
        origin_position: u64,
        event_position: u64,
    ) -> Self {
        let WorldRecord::Navigated(navigation) = &record.record else {
            unreachable!("navigated head")
        };
        let generation = navigation.selected.generation;
        Self {
            record,
            generation,
            origin_position,
            event_position,
        }
    }
    pub(in crate::durability) fn program_record(&self) -> &DecodedWorldRecord {
        &self.record
    }
    pub(crate) fn origin_position(&self) -> u64 {
        self.origin_position
    }
    pub(crate) fn event_position(&self) -> u64 {
        self.event_position
    }
    pub(crate) fn record(&self) -> &DecodedWorldRecord {
        &self.record
    }

    pub(crate) fn fields(
        &self,
    ) -> (
        &DurableProductBranchIdentity,
        DurableProductBranchIncarnation,
        DurableCompositeCommitIdentity,
        DurableProductReferenceGeneration,
    ) {
        let (branch, incarnation, commit) = branch_fields(&self.record);
        (branch, incarnation, commit, self.generation)
    }
    pub(crate) fn matches(&self, expected: &DurableWorldHead) -> bool {
        let (branch, incarnation, commit) = branch_fields(&self.record);
        branch == &expected.branch
            && incarnation == expected.incarnation
            && commit == expected.commit
            && self.commit_generation() == expected.commit_generation
            && self.generation == expected.generation
    }
    /// The recorded topological generation of the selected commit.
    pub(crate) fn commit_generation(&self) -> u64 {
        match &self.record.record {
            WorldRecord::Branch { head, .. } => head.commit_generation,
            WorldRecord::BranchCreated(created) => created.intent.destination.commit_generation,
            WorldRecord::OpenAttempt(open) => open.commit_generation,
            WorldRecord::Navigated(navigation) => navigation.selected.commit_generation,
            _ => unreachable!("only a branch origin, occurrence or step owns a head"),
        }
    }

    /// The recorded first parent of the selected commit, when it has one.
    pub(crate) fn mainline(&self) -> Option<DurableCompositeCommitIdentity> {
        match &self.record.record {
            WorldRecord::OpenAttempt(open) => Some(open.expected.commit),
            WorldRecord::BranchCreated(created)
                if created.intent.destination.commit != created.intent.source.commit =>
            {
                Some(created.intent.source.commit)
            }
            _ => None,
        }
    }

    /// The recorded second parent of the selected commit, when it is a merge.
    pub(crate) fn merged_source(&self) -> Option<DurableCompositeCommitIdentity> {
        match &self.record.record {
            WorldRecord::OpenAttempt(open) => open
                .source
                .filter(|source| source.role == WorldMovementRole::Merged)
                .map(|source| source.commit),
            _ => None,
        }
    }

    pub(crate) fn represents_open(
        &self,
        expected: &crate::durability::WorldOpenAttemptRecord,
    ) -> bool {
        matches!(&self.record.record, WorldRecord::OpenAttempt(open) if open == expected)
    }
}
fn branch_fields(
    record: &DecodedWorldRecord,
) -> (
    &DurableProductBranchIdentity,
    DurableProductBranchIncarnation,
    DurableCompositeCommitIdentity,
) {
    match &record.record {
        WorldRecord::Branch { head, .. } | WorldRecord::BranchClosed { head, .. } => {
            (&head.branch, head.incarnation, head.commit)
        }
        WorldRecord::BranchCreated(created) => {
            let head = &created.intent.destination;
            (&head.branch, head.incarnation, head.commit)
        }
        WorldRecord::OpenAttempt(open) => (
            &open.expected.branch,
            open.expected.incarnation,
            open.commit,
        ),
        WorldRecord::Navigated(navigation) => {
            let head = &navigation.selected;
            (&head.branch, head.incarnation, head.commit)
        }
        WorldRecord::Owner { .. }
        | WorldRecord::PlannedSignalLeg(_)
        | WorldRecord::Occurrence { .. }
        | WorldRecord::Released { .. }
        | WorldRecord::Continued { .. }
        | WorldRecord::CreationIntent(_)
        | WorldRecord::CreationReleased { .. }
        | WorldRecord::RootAdopted { .. }
        | WorldRecord::ReferencePolicy(_)
        | WorldRecord::HistoryRetired { .. } => {
            unreachable!("only a branch origin or occurrence owns a head")
        }
    }
}

pub(crate) struct WorldCheckpointImage {
    pub(crate) selected_mainline: ExecutionOrderedMap<u64, crate::history::CheckpointMainlineEntry>,
    pub(crate) binding: WorldDurableHomeBinding,
    pub(crate) coverage: WorldCheckpointCoverage,
    pub(crate) owner: Option<WorldOwnerRecordLocation>,
    pub(crate) frontiers: WorldIdentityFrontiers,
    pub(crate) branches: ExecutionOrderedMap<DurableProductBranchIncarnation, WorldBranchImageKey>,
    pub(crate) root_adoptions: ExecutionOrderedMap<u64, (Arc<DecodedWorldRecord>, [u8; 32])>,
    /// Workspace steps, in journal order.
    pub(crate) navigations: ExecutionOrderedMap<u64, (Arc<DecodedWorldRecord>, [u8; 32])>,
    /// Protection changes and tags, in journal order.
    pub(crate) reference_policies: ExecutionOrderedMap<u64, (Arc<DecodedWorldRecord>, [u8; 32])>,
    /// The references admitted, each after everything it depends on.
    pub(crate) admitted_order: ExecutionOrderedMap<
        u64,
        (
            DurableProductBranchIncarnation,
            DurableProductReferenceGeneration,
        ),
    >,
    pub(crate) selected_root: Option<DurableProductBranchIncarnation>,
    /// Every branch the admitted root history selected, in journal order.
    pub(crate) served_roots: Vec<DurableProductBranchIncarnation>,
    pub(crate) retired_branches:
        ExecutionOrderedMap<DurableProductBranchIncarnation, AdmittedWorldBranchRetirement>,
    pub(crate) history_retirements: ExecutionOrderedMap<u64, AdmittedWorldHistoryRetirement>,
    pub(crate) collected_history_retirements: ExecutionOrderedMap<u64, ()>,
    pub(crate) retired_history: ExecutionOrderedMap<DurableCompositeCommitIdentity, ()>,
    pub(crate) occurrences: ExecutionOrderedMap<u64, AdmittedWorldOccurrence>,
    pub(crate) creations: ExecutionOrderedMap<
        DurableCompositePublicationAttemptIdentity,
        AdmittedWorldCreationIntent,
    >,
    pub(crate) created:
        ExecutionOrderedMap<DurableCompositePublicationAttemptIdentity, RecordedWorldBranchCreated>,
    pub(crate) creation_releases: ExecutionOrderedMap<
        DurableCompositePublicationAttemptIdentity,
        AdmittedWorldCreationRelease,
    >,
    pub(crate) collected_occurrences: ExecutionOrderedMap<u64, CollectedWorldOccurrence>,
    pub(crate) collected_steps: ExecutionOrderedMap<
        (
            DurableProductBranchIncarnation,
            DurableProductReferenceGeneration,
            u8,
        ),
        CollectedWorldHistoryStep,
    >,
    pub(crate) history: ExecutionOrderedMap<DurableCompositeCommitIdentity, WorldImageHead>,
    // Incarnations are globally issued by this owner, independently of names.
    // A shared composite commit can therefore retain several exact references.
    pub(crate) references: ExecutionOrderedMap<
        (
            DurableProductBranchIncarnation,
            DurableProductReferenceGeneration,
        ),
        WorldImageHead,
    >,
    pub(crate) commit_references: ExecutionOrderedMap<
        (
            DurableCompositeCommitIdentity,
            DurableProductBranchIncarnation,
        ),
        WorldImageHead,
    >,
    pub(crate) heads: ExecutionOrderedMap<WorldBranchImageKey, WorldImageHead>,
    pub(crate) opens:
        ExecutionOrderedMap<DurableCompositePublicationAttemptIdentity, AdmittedWorldOpenAttempt>,
    pub(crate) dispositions:
        ExecutionOrderedMap<DurableCompositePublicationAttemptIdentity, AdmittedWorldDisposition>,
    pub(crate) planned_legs: ExecutionOrderedMap<
        DurableCompositePublicationAttemptIdentity,
        crate::durability::AdmittedWorldPlannedSignalLeg,
    >,
}
impl WorldCheckpointImage {
    pub(crate) fn empty(binding: &WorldDurableHomeBinding) -> Self {
        Self {
            binding: binding.clone(),
            selected_mainline: Default::default(),
            coverage: Default::default(),
            owner: None,
            frontiers: Default::default(),
            branches: Default::default(),
            retired_branches: Default::default(),
            root_adoptions: Default::default(),
            navigations: Default::default(),
            reference_policies: Default::default(),
            admitted_order: Default::default(),
            selected_root: None,
            served_roots: Vec::new(),
            history_retirements: Default::default(),
            collected_history_retirements: Default::default(),
            retired_history: Default::default(),
            occurrences: Default::default(),
            creations: Default::default(),
            created: Default::default(),
            creation_releases: Default::default(),
            collected_occurrences: Default::default(),
            collected_steps: Default::default(),
            history: Default::default(),
            references: Default::default(),
            commit_references: Default::default(),
            heads: Default::default(),
            opens: Default::default(),
            dispositions: Default::default(),
            planned_legs: Default::default(),
        }
    }

    pub(crate) fn first_branch(&self) -> Option<&WorldBranchImageKey> {
        self.branches.entry_at(0).map(|(_, key)| key)
    }
}
impl std::fmt::Debug for WorldCheckpointImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorldCheckpointImage")
            .field("coverage", &self.coverage)
            .field("branches", &self.branches.len())
            .field("opens", &self.opens.len())
            .field("occurrences", &self.occurrences.len())
            .field("dispositions", &self.dispositions.len())
            .finish_non_exhaustive()
    }
}
