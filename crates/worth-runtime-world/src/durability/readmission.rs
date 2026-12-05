//! Owner-frame readmission and cross-journal consistency. These are recovered
//! descriptions, never Native performed capabilities or live product heads.
use super::{DecodedWorldRecord, WorldCheckpointImage, WorldDurableMediumDenial, WorldRecord};
use worth_foundational::facade::{
    CompositeAttemptAssociation, DurableProductUnpublishedOwnerEffectsIdentity, WorldDurableJournal,
};
use worth_foundational::Sha256Digest;
mod collected_occurrence;
mod creation;
mod creation_admission;
mod disposition;
pub(crate) use collected_occurrence::CollectedWorldOccurrence;
pub(crate) use creation::{
    AdmittedWorldCreationIntent, AdmittedWorldCreationRelease, RecordedWorldBranchCreated,
};
mod dependency_order;
mod journal;
pub(in crate::durability) use journal::insert;
mod navigation;
mod occurrence;
mod occurrence_admission;
mod reference_history;
mod retirement;
pub(crate) use dependency_order::CollectedWorldHistoryStep;
pub(crate) use disposition::{AdmittedWorldDisposition, PreparedWorldReleasedDisposition};
pub(crate) use retirement::{AdmittedWorldBranchRetirement, AdmittedWorldHistoryRetirement};
mod open;
mod planned_leg;
pub(crate) use occurrence::{AdmittedWorldOccurrence, AdmittedWorldOccurrenceLocation};
pub(crate) use open::{AdmittedWorldOpenAttempt, ExpectedReclaim};
pub(crate) use planned_leg::AdmittedWorldPlannedSignalLeg;

#[derive(Debug)]
pub enum WorldReadmissionDenial {
    AuthoredAttachment(Box<crate::lifecycle::RuntimeWorldAuthoredSignalAttachmentDenial>),
    JournalSourceMismatch,
    OccurrenceEvidenceMismatch,
    HistoryAdmission(crate::history::CompositeHistoryCatalogDenial),
    HistoryRetention(crate::branch::RuntimeWorldBootstrapNoEffectCause),
    NativeCustody {
        cause: Box<WorldReadmissionDenial>,
        custody: Box<super::WorldNativeReadmissionCustody>,
    },
    NativeForkRetirement(worth_relational::facade::branch::RelationalBranchBasisRetirementDenial),
    NativeForkDiscovery(worth_relational::facade::durability::RelationalForkReadmissionCause),
    NativeFork(Box<worth_relational::facade::durability::RefusedRelationalForkReadmission>),
    NativeDiscovery(worth_relational::facade::durability::RelationalAssociatedEffectRefusal),
    NativeComponent(Box<worth_relational::facade::durability::RefusedRelationalRecordedComponent>),
    NativePublication(
        Box<worth_relational::facade::durability::RefusedRelationalPublicationReadmission>,
    ),
    NativeSuccessor(worth_relational::facade::durability::RelationalRecordedSuccessorRefusal),
    NativeSettlementRequired,
    OrphanNativeAssociation,
    OrphanSignalAssociation,
    DuplicateNativeEffect,
    MalformedNativeAssociation,
    DispositionEvidenceMismatch,
    ProgramRevisionMismatch,
    OccurrenceReadmissionRequired,
    RecoveryCapacity,
    ExecutionInstallation(crate::lifecycle::RuntimeWorldBuildDenial),
    Medium(WorldDurableMediumDenial),
    IdentityExhaustion(crate::identity::RuntimeWorldIdentityExhaustion),
    WrongJournal,
    ForeignOwner,
    DuplicateIdentity,
    MissingOpenAttempt,
    MissingCreationIntent,
    ConflictingCreationIntent,
    CreationEvidenceMismatch,
    ConflictingOpenAttempt,
    ConflictingDisposition,
    MissingPredecessor,
    BranchLineage,
    FutureIncarnation,
    NativeReadmissionRequired,
    RootPreparation(Box<super::RefusedWorldRootReadmission>),
    AuthoredSignalRequired,
    SignalDiscovery(Box<worth_signal::facade::durability::SignalOwnerReadmissionDenial>),
    SignalSource(Box<worth_signal::facade::durability::SignalSourcePointReadmissionDenial>),
    SignalRetirement(Box<crate::lifecycle::WorldSignalRetirementDenial>),
    BridgeBaseline(worth_runtime_bridge::facade::RuntimeWorldBaselineRefusal),
    NativeRecorded(worth_relational::facade::branch::RelationalRecordedComponentRefusal),
    RootAdmission(crate::branch::RuntimeWorldBootstrapNoEffectCause),
    FreshWorldSourceNotEmpty,
    NativeFreshSource(worth_relational::facade::durability::RelationalRecoveryStop),
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) enum RecoveredCustodyDisposition {
    Released(Option<super::WorldRelationalReleaseEvidence>),
    Continued,
}

pub(crate) type WorldRecoveredJournalState = WorldCheckpointImage;

use worth_execution::report::Disposition::{CorrectInput, Escalate, Reauthorize, Retry};
use worth_execution::report::RetryHint::AfterBackoff;

crate::denial_report::world_denial_report!(WorldReadmissionDenial, "readmission", {
    Self::AuthoredAttachment(cause) => (
        "authored_attachment",
        "The authored Signal attachment could not be readmitted.",
        (from cause.as_ref())
    ),
    Self::JournalSourceMismatch => (
        "journal_source_mismatch",
        "The readmission source disagrees with the World journal.",
        (Invariant, Escalate)
    ),
    Self::OccurrenceEvidenceMismatch => (
        "occurrence_evidence_mismatch",
        "World occurrence evidence failed validation.",
        (Invariant, Escalate)
    ),
    Self::HistoryAdmission(cause) => (
        "history_admission",
        "The World history catalog refused readmission.",
        (from cause)
    ),
    Self::HistoryRetention(cause) => (
        "history_retention",
        "The World could not retain the readmitted history.",
        (from cause)
    ),
    Self::NativeCustody { cause, .. } => (
        "native_custody",
        "Relational custody remains retained after World readmission failed.",
        (Indeterminate, Escalate); cause.as_ref()
    ),
    Self::NativeForkRetirement(cause) => (
        "native_fork_retirement",
        "The Relational fork retirement was refused during readmission.",
        (via crate::denial_report::native_branch_retirement(cause))
    ),
    Self::NativeForkDiscovery(cause) => (
        "native_fork_discovery",
        "Relational could not discover the recorded fork.",
        (via crate::denial_report::native_fork(cause))
    ),
    Self::NativeFork(cause) => (
        "native_fork",
        "Relational could not readmit the recorded fork.",
        (via crate::denial_report::native_fork(cause.cause()))
    ),
    Self::NativeDiscovery(cause) => (
        "native_discovery",
        "Relational could not discover the associated effect.",
        (via crate::denial_report::native_discovery(cause))
    ),
    Self::NativeComponent(cause) => (
        "native_component",
        "Relational refused the recorded component.",
        (via crate::denial_report::native_component(cause))
    ),
    Self::NativePublication(cause) => (
        "native_publication",
        "Relational refused publication readmission.",
        (via crate::denial_report::native_publication(cause))
    ),
    Self::NativeSuccessor(cause) => (
        "native_successor",
        "Relational refused the recorded successor.",
        (via crate::denial_report::native_successor(cause))
    ),
    Self::NativeSettlementRequired => (
        "native_settlement_required",
        "Relational settlement is required to readmit the World occurrence.",
        (Indeterminate, Escalate)
    ),
    Self::OrphanNativeAssociation => (
        "orphan_native_association",
        "A Relational association has no matching World occurrence.",
        (Defect, Escalate)
    ),
    Self::OrphanSignalAssociation => (
        "orphan_signal_association",
        "A Signal association has no matching World occurrence.",
        (Defect, Escalate)
    ),
    Self::DuplicateNativeEffect => (
        "duplicate_native_effect",
        "More than one Relational effect claims the World occurrence.",
        (Defect, Escalate)
    ),
    Self::MalformedNativeAssociation => (
        "malformed_native_association",
        "The Relational association failed World validation.",
        (Defect, Escalate)
    ),
    Self::DispositionEvidenceMismatch => (
        "disposition_evidence_mismatch",
        "The World disposition disagrees with the recorded evidence.",
        (Invariant, Escalate)
    ),
    Self::ProgramRevisionMismatch => (
        "program_revision_mismatch",
        "Readmission evidence names a different World program revision.",
        (Invariant, Escalate)
    ),
    Self::OccurrenceReadmissionRequired => (
        "occurrence_readmission_required",
        "The durable World occurrence must be readmitted first.",
        (Indeterminate, Escalate)
    ),
    Self::RecoveryCapacity => (
        "recovery_capacity",
        "The World recovery catalog has no available capacity.",
        (Exhausted, Retry(AfterBackoff))
    ),
    Self::ExecutionInstallation(cause) => (
        "execution_installation",
        "World readmission could not install execution policy.",
        (from cause)
    ),
    Self::Medium(cause) => ("medium", "The durable medium refused World readmission.", (from cause)),
    Self::IdentityExhaustion(cause) => (
        "identity_exhaustion",
        "World readmission could not issue an identity.",
        (from cause)
    ),
    Self::WrongJournal => (
        "wrong_journal",
        "The readmission selected a different World journal.",
        (Authorization, Reauthorize)
    ),
    Self::ForeignOwner => (
        "foreign_owner",
        "The readmission evidence belongs to another World owner.",
        (Authorization, Reauthorize)
    ),
    Self::DuplicateIdentity => (
        "duplicate_identity",
        "A durable World identity occurs more than once.",
        (Defect, Escalate)
    ),
    Self::MissingOpenAttempt => (
        "missing_open_attempt",
        "The World journal is missing the original open attempt.",
        (Defect, Escalate)
    ),
    Self::MissingCreationIntent => (
        "missing_creation_intent",
        "The World journal is missing the original creation intent.",
        (Defect, Escalate)
    ),
    Self::ConflictingCreationIntent => (
        "conflicting_creation_intent",
        "The World journal contains conflicting creation intents.",
        (Defect, Escalate)
    ),
    Self::CreationEvidenceMismatch => (
        "creation_evidence_mismatch",
        "The recorded World creation evidence disagrees with the intent.",
        (Invariant, Escalate)
    ),
    Self::ConflictingOpenAttempt => (
        "conflicting_open_attempt",
        "The World journal contains conflicting open attempts.",
        (Defect, Escalate)
    ),
    Self::ConflictingDisposition => (
        "conflicting_disposition",
        "The World journal contains conflicting dispositions.",
        (Defect, Escalate)
    ),
    Self::MissingPredecessor => (
        "missing_predecessor",
        "The World journal is missing a required predecessor.",
        (Defect, Escalate)
    ),
    Self::BranchLineage => (
        "branch_lineage",
        "The recorded World branch lineage failed validation.",
        (Invariant, Escalate)
    ),
    Self::FutureIncarnation => (
        "future_incarnation",
        "The World evidence belongs to a later Home incarnation.",
        (Invariant, Escalate)
    ),
    Self::NativeReadmissionRequired => (
        "native_readmission_required",
        "The Relational owner must readmit its effect first.",
        (Indeterminate, Escalate)
    ),
    Self::RootPreparation(cause) => (
        "root_preparation",
        "Root preparation failed and the readmitted custody was retained.",
        (Indeterminate, Escalate); cause.as_ref()
    ),
    Self::AuthoredSignalRequired => (
        "authored_signal_required",
        "World readmission requires an authored Signal source.",
        (Authorization, Reauthorize)
    ),
    Self::SignalDiscovery(cause) => (
        "signal_discovery",
        "Signal could not discover the recorded World effect.",
        (via crate::denial_report::signal_readmission(cause))
    ),
    Self::SignalSource(cause) => (
        "signal_source",
        "Signal refused the recorded World source point.",
        (via crate::denial_report::signal_source_point(cause))
    ),
    Self::SignalRetirement(_) => (
        "signal_retirement",
        "The readmitted World could not complete a disposed Signal branch retirement.",
        (Unavailable, Retry(AfterBackoff))
    ),
    Self::BridgeBaseline(cause) => (
        "bridge_baseline",
        "Bridge refused the World readmission baseline.",
        (via crate::denial_report::bridge_baseline(cause))
    ),
    Self::NativeRecorded(cause) => (
        "native_recorded",
        "Relational refused the recorded World component.",
        (via crate::denial_report::recorded_component(cause))
    ),
    Self::RootAdmission(cause) => (
        "root_admission",
        "The World refused readmission of its root.",
        (from cause)
    ),
    Self::FreshWorldSourceNotEmpty => (
        "fresh_world_source_not_empty",
        "Fresh World initialization requires an empty source.",
        (InvalidInput, CorrectInput)
    ),
    Self::NativeFreshSource(cause) => (
        "native_fresh_source",
        "Relational refused inspection of the fresh World source.",
        (with crate::denial_report::recovery_stop_posture(cause)); cause
    ),
});
