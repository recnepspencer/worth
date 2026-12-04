use super::WorldRelationalReleaseEvidence;
use std::sync::Arc;
mod creation;
mod movement;
mod navigation;
pub(crate) use navigation::WorldNavigationRecord;
mod reference_policy;
pub(crate) use movement::{WorldMovementRole, WorldMovementSource};
pub(crate) use reference_policy::{WorldReferencePolicyChange, WorldReferencePolicyRecord};
mod occurrence_stamp;
mod owner_evidence;
pub(crate) use creation::{
    WorldBranchCreatedRecord, WorldCreatedBranchOwnerEvidence, WorldCreationIntentRecord,
    WorldRecordedRelationalCreationPlan, WorldRelationalForkEvidence,
};
pub(crate) use occurrence_stamp::WorldOccurrenceStamp;
pub(crate) use owner_evidence::{WorldOccurrenceOwnerEvidence, WorldSignalEvidence};

mod record_input;
pub(crate) use record_input::{
    WorldArtifactInput, WorldCreationIntentInput, WorldHeadInput, WorldOpenAttemptInput,
    WorldRelationalCreationInput,
};
mod record_custody;
pub(crate) use record_custody::PreparedWorldArtifact;
pub(crate) use record_custody::WorldArtifactFrame;
#[cfg(test)]
mod retention_tests;
use worth_foundational::facade::{
    BoundaryProtocolUnsupportedVersion, BoundaryProtocolVersion, CompositeAttemptAssociation,
    DurableCompositeCommitIdentity, DurableProductBranchIdentity, DurableProductBranchIncarnation,
    DurableProductReferenceGeneration, DurableProductUnpublishedOwnerEffectsIdentity,
    DurableWorldOwnerIdentity, HomeIncarnation, WorldDurableJournal,
};
use worth_proof::ReferenceMoveDecision;
pub const WORLD_ARTIFACT_VERSION: BoundaryProtocolVersion = BoundaryProtocolVersion::new(11);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DurableWorldHead {
    pub(crate) branch: DurableProductBranchIdentity,
    pub(crate) incarnation: DurableProductBranchIncarnation,
    pub(crate) generation: DurableProductReferenceGeneration,
    pub(crate) commit: DurableCompositeCommitIdentity,
    /// The selected commit's topological generation.
    pub(crate) commit_generation: u64,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorldOpenAttemptRecord {
    pub(crate) component_intent: WorldOpenComponentIntent,
    pub(crate) association: CompositeAttemptAssociation,
    pub(crate) commit: DurableCompositeCommitIdentity,
    pub(crate) custody: DurableProductUnpublishedOwnerEffectsIdentity,
    /// Exact predecessor retained by this original while its recovery is pending.
    /// The occurrence or release record settles the original's claim.
    pub(crate) expected: DurableWorldHead,
    pub(crate) program_revision: [u8; 32],
    /// The generation of `commit`.
    pub(crate) commit_generation: u64,
    pub(crate) source: Option<WorldMovementSource>,
    /// The decision this movement was admitted under. Recovery replays it.
    pub(crate) movement: Option<ReferenceMoveDecision>,
}
/// Which owners an original open attempt declared it would change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldOpenComponentIntent {
    RelationalOnly,
    SignalOnly,
    RelationalAndSignal,
}

impl WorldOpenComponentIntent {
    pub(crate) fn from_publication(intent: &crate::publication::CompositeComponentIntent) -> Self {
        use crate::publication::CompositeComponentIntent as Intent;
        match intent {
            Intent::RelationalOnly(_) => Self::RelationalOnly,
            Intent::SignalOnly => Self::SignalOnly,
            Intent::RelationalAndSignal(_) => Self::RelationalAndSignal,
        }
    }
}
impl WorldOpenComponentIntent {
    pub(crate) const fn changes_relational(self) -> bool {
        match self {
            Self::RelationalOnly | Self::RelationalAndSignal => true,
            Self::SignalOnly => false,
        }
    }
}
/// The Signal leg a mixed original planned, recorded before Native's effect.
/// DATA in Bridge's own versioned section; it grants no publication.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorldPlannedSignalLegRecord {
    pub(crate) association: CompositeAttemptAssociation,
    pub(crate) custody: DurableProductUnpublishedOwnerEffectsIdentity,
    pub(crate) leg: worth_runtime_bridge::facade::BridgePlannedDefinitionLeg,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorldRelationalEvidence {
    pub(crate) commit: u64,
    pub(crate) position: u64,
    pub(crate) digest: [u8; 32],
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorldBranchClosure {
    Retired,
    Archived,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum WorldRecord {
    Owner {
        owner: DurableWorldOwnerIdentity,
    },
    Branch {
        head: DurableWorldHead,
        bootstrap: worth_foundational::facade::DurableWorldBootstrapAttemptIdentity,
        program_revision: [u8; 32],
        components: super::RecordedWorldInitialComponents,
    },
    OpenAttempt(WorldOpenAttemptRecord),
    PlannedSignalLeg(WorldPlannedSignalLegRecord),
    CreationIntent(WorldCreationIntentRecord),
    BranchCreated(WorldBranchCreatedRecord),
    CreationReleased {
        association: CompositeAttemptAssociation,
        custody: DurableProductUnpublishedOwnerEffectsIdentity,
    },
    RootAdopted {
        expected: DurableWorldHead,
        selected: DurableWorldHead,
        publishing_incarnation: HomeIncarnation,
        movement: Option<ReferenceMoveDecision>,
        group_label: Option<std::sync::Arc<str>>,
    },
    /// A workspace step: the reference selects a retained commit again.
    Navigated(WorldNavigationRecord),
    BranchClosed {
        head: DurableWorldHead,
        retiring_incarnation: HomeIncarnation,
        closure: WorldBranchClosure,
        movement: Option<ReferenceMoveDecision>,
    },
    ReferencePolicy(WorldReferencePolicyRecord),
    HistoryRetired {
        owner: DurableWorldOwnerIdentity,
        commits: Vec<DurableCompositeCommitIdentity>,
        retiring_incarnation: HomeIncarnation,
    },
    Occurrence {
        open: WorldOpenAttemptRecord,
        owners: WorldOccurrenceOwnerEvidence,
        stamp: WorldOccurrenceStamp,
    },
    Released {
        association: CompositeAttemptAssociation,
        custody: DurableProductUnpublishedOwnerEffectsIdentity,
        relational: Option<WorldRelationalReleaseEvidence>,
    },
    Continued {
        association: CompositeAttemptAssociation,
        custody: DurableProductUnpublishedOwnerEffectsIdentity,
    },
}
impl WorldRecord {
    pub(crate) fn owner(&self) -> DurableWorldOwnerIdentity {
        match self {
            Self::Owner { owner } => *owner,
            Self::Branch { head, .. } | Self::BranchClosed { head, .. } => head.branch.owner(),
            Self::RootAdopted { expected, .. } => expected.branch.owner(),
            Self::Navigated(navigation) => navigation.expected.branch.owner(),
            Self::ReferencePolicy(policy) => policy.head.branch.owner(),
            Self::HistoryRetired { owner, .. } => *owner,
            Self::CreationIntent(intent) => intent.association.attempt().owner(),
            Self::BranchCreated(created) => created.intent.association.attempt().owner(),
            Self::CreationReleased { association, .. } => association.attempt().owner(),
            Self::OpenAttempt(open) | Self::Occurrence { open, .. } => {
                open.association.attempt().owner()
            }
            Self::PlannedSignalLeg(planned) => planned.association.attempt().owner(),
            Self::Released { association, .. } | Self::Continued { association, .. } => {
                association.attempt().owner()
            }
        }
    }
    pub(crate) const fn journal(&self) -> WorldDurableJournal {
        match self {
            Self::Owner { .. }
            | Self::Branch { .. }
            | Self::BranchCreated(_)
            | Self::RootAdopted { .. }
            | Self::Navigated(_)
            | Self::ReferencePolicy(_)
            | Self::BranchClosed { .. } => WorldDurableJournal::Branches,
            Self::OpenAttempt(_)
            | Self::PlannedSignalLeg(_)
            | Self::Released { .. }
            | Self::Continued { .. }
            | Self::CreationIntent(_)
            | Self::CreationReleased { .. }
            | Self::HistoryRetired { .. } => WorldDurableJournal::Custody,
            Self::Occurrence { .. } => WorldDurableJournal::Occurrences,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorldDurableFrameDenial {
    Malformed,
    UnsupportedVersion(BoundaryProtocolUnsupportedVersion),
    WrongHome,
    IdentityMismatch,
    SizeLimit,
    DigestMismatch,
}
/// An owner-framed publication subject. Bytes are opaque to the Home adapter.
/// Public callers cannot manufacture a writable artifact from descriptive IDs.
#[derive(Clone, Debug)]
pub struct WorldDurableArtifact {
    original: Arc<record_custody::WorldArtifactMeaning>,
}
impl WorldDurableArtifact {
    /// Whether both values retain the same original owner-framed allocation.
    /// This correlation grants no publication or recovery authority.
    pub fn same_subject(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.original, &other.original)
    }
    pub(crate) fn from_input(
        input: WorldArtifactInput<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, super::WorldDurableMediumDenial> {
        let prepared = PreparedWorldArtifact::prepare(input.name_bytes()?, execution)?;
        let record = input.materialize()?;
        let bytes = super::codec::encode(&record, execution)?.into_immutable_bytes();
        Ok(prepared.complete_owned(record, WorldArtifactFrame::from_encoded(bytes)))
    }
    pub(crate) fn from_readmitted_open(
        source: &super::AdmittedWorldOpenAttempt,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, super::WorldDurableMediumDenial> {
        // The original decoder already admitted and owns these exact names.
        let prepared = PreparedWorldArtifact::prepare(0, execution)?;
        let bytes =
            super::codec::encode(&source.record().record, execution)?.into_immutable_bytes();
        Ok(prepared.complete_readmitted(
            source.record().clone(),
            WorldArtifactFrame::from_encoded(bytes),
        ))
    }
    pub(crate) fn record(&self) -> &WorldRecord {
        self.original.record()
    }
    pub(crate) fn open_attempt(&self) -> Option<&WorldOpenAttemptRecord> {
        match self.record() {
            WorldRecord::OpenAttempt(open) => Some(open),
            WorldRecord::Owner { .. }
            | WorldRecord::Branch { .. }
            | WorldRecord::PlannedSignalLeg(_)
            | WorldRecord::Occurrence { .. }
            | WorldRecord::Released { .. }
            | WorldRecord::Continued { .. }
            | WorldRecord::CreationIntent(_)
            | WorldRecord::BranchCreated(_)
            | WorldRecord::CreationReleased { .. }
            | WorldRecord::BranchClosed { .. }
            | WorldRecord::RootAdopted { .. }
            | WorldRecord::Navigated(_)
            | WorldRecord::ReferencePolicy(_)
            | WorldRecord::HistoryRetired { .. } => None,
        }
    }
    pub fn as_bytes(&self) -> &[u8] {
        self.original.bytes()
    }
    pub fn journal(&self) -> WorldDurableJournal {
        self.record().journal()
    }
}

impl worth_foundational::facade::DurableArtifactRetention for WorldDurableArtifact {
    const RETENTION_CLASS: worth_foundational::facade::RetentionClass =
        worth_foundational::facade::RetentionClass::Authoritative;
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Reauthorize};

crate::denial_report::world_denial_report!(WorldDurableFrameDenial, "durable_frame", {
    Self::Malformed => ("malformed", "The durable World frame is malformed.", (Defect, Escalate)),
    Self::UnsupportedVersion(_) => (
        "unsupported_version",
        "The durable World frame version is unsupported.",
        (InvalidInput, CorrectInput)
    ),
    Self::WrongHome => (
        "wrong_home",
        "The durable World frame belongs to another Home.",
        (Authorization, Reauthorize)
    ),
    Self::IdentityMismatch => (
        "identity_mismatch",
        "The durable World frame failed identity validation.",
        (Defect, Escalate)
    ),
    Self::SizeLimit => (
        "size_limit",
        "The durable World frame exceeds its size or backing limit.",
        (Exhausted, Final)
    ),
    Self::DigestMismatch => (
        "digest_mismatch",
        "The durable World frame failed digest validation.",
        (Defect, Escalate)
    ),
});
