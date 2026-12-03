//! Query owns the strict obligation history; Store transports opaque frames.
//!
//! Home frames use version two. Version three adds an owning occurrence to a
//! branch acquisition. Each frame includes a nonzero local publication
//! generation. A resumed original keeps identical bytes. A new logical publish
//! after proven no-effect allocates another generation at the same next position.
//! Gaps are valid; committed generations strictly increase. This is correlation,
//! never obligation identity, a capability, or a serialized Home incarnation.
//! The live allocator is seeded only after cold fold and is not reset on failure.
//! On reopen, an uncompacted no-effect disappears; a compacted terminal belongs
//! to the prior physical namespace checkpoint generation. Actual physical key
//! issuance, not runtime identity, separates that prior equivalence class.
use std::collections::BTreeMap;
use worth_foundational::facade::{
    CanonicalDigestId, DurableCompositePublicationAttemptIdentity, DurableProductBranchIncarnation,
    HomeIdentity, ProgramSupportObligationIdentity, ProgramSupportObligationKind,
    ProgramSupportStatus,
};
mod original_operation;
pub use original_operation::{
    QueryOriginalOperationData, QueryOriginalOperationObligation, QueryOriginalOperationPosition,
    QueryOriginalOperationRecord,
};
mod adoption;
pub use adoption::{
    QueryAdoptionPerformedDescription, QueryAdoptionRecord, QueryBranchAdoptionObligation,
    QueryStoppedBranchSetObligation,
};
mod branch_custody;
mod codec;
mod cold_release;
pub use cold_release::{
    QueryColdObligationFold, QueryColdRelease, QueryColdReleaseSubject, QueryColdReleaseTerminal,
    QueryEndedIncarnation,
};
mod conditional_decision;
pub use conditional_decision::{
    QueryConditionalDecision, QueryConditionalDecisionRecord, QueryConditionalOriginal,
    QueryConditionalPosture,
};
mod resource;
pub use resource::{
    QueryResourceHandoff, QueryResourceObligation, QueryResourceOriginal, QueryResourceRecord,
    QueryResourceRelease, QueryResourceResultKind,
};
mod owned_async;
pub use owned_async::{
    QueryOwnedAsyncContinuation, QueryOwnedAsyncDefinition, QueryOwnedAsyncObligation,
    QueryOwnedAsyncPosture, QueryOwnedAsyncRecord, QueryOwnedAsyncRequestGeneration,
    QueryOwnedAsyncRetention, QueryOwnedAsyncRetryCause, QueryOwnedAsyncTerminal,
};
mod managed_run;
pub use managed_run::{
    QueryManagedExecutionRelease, QueryManagedRunObligation, QueryManagedRunPosture,
    QueryManagedRunRecord, QueryManagedRunRecovery, QueryManagedRunResources,
    QueryManagedWorkflowCleanupRoute, QueryManagedYieldRecoveryState,
};
mod generation;
mod ledger;
pub(crate) mod ledger_inspect;
mod medium;
mod originals;
mod output_custody;
mod program_support;
pub use generation::QueryObligationPublicationGenerations;
pub use ledger::QueryObligationLedger;
pub use medium::*;
pub use output_custody::{
    QueryAcceptedOutputRecord, QueryAcceptedOutputReference, QueryOutputBlob,
    QueryOutputBlobReferences, QueryOutputDemandObligation, QueryOutputDemandRecord,
    QueryOutputSourceObligation, QueryOutputSourceRecord,
};
pub use program_support::{QueryProgramSupportObligation, QueryProgramSupportRecord};

/// Maximum encoded frame size shared by Query admission and Store journal reads.
pub const QUERY_OBLIGATION_FRAME_MAX_BYTES: u64 = 64 * 1024;
mod managed_cleanup;
pub use managed_cleanup::{
    QueryManagedCleanupObligation, QueryManagedCleanupOriginal, QueryManagedCleanupRecord,
    QueryManagedCleanupRelease,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QueryObligationRecord {
    OriginalOperation(QueryOriginalOperationRecord),
    Adoption(QueryAdoptionRecord),
    ProgramSupport(QueryProgramSupportRecord),
    ManagedCleanup(QueryManagedCleanupRecord),
    ConditionalDecision(QueryConditionalDecisionRecord),
    ManagedRun(QueryManagedRunRecord),
    OwnedAsync(QueryOwnedAsyncRecord),
    Resource(QueryResourceRecord),
    OutputSource(QueryOutputSourceRecord),
    OutputDemand(QueryOutputDemandRecord),
    AcceptedOutput(QueryAcceptedOutputReference),
    AcceptedOutputGroup(Vec<QueryAcceptedOutputReference>),
    PreparedSettlementOutputs(Vec<QueryAcceptedOutputReference>),
    DischargedSettlementOutputs(worth_foundational::facade::DurableCompositeCommitIdentity),
    ColdRelease(QueryColdRelease),
}
impl From<QueryColdRelease> for QueryObligationRecord {
    fn from(release: QueryColdRelease) -> Self {
        Self::ColdRelease(release)
    }
}
impl From<QueryOutputSourceRecord> for QueryObligationRecord {
    fn from(record: QueryOutputSourceRecord) -> Self {
        Self::OutputSource(record)
    }
}
impl From<QueryOutputDemandRecord> for QueryObligationRecord {
    fn from(record: QueryOutputDemandRecord) -> Self {
        Self::OutputDemand(record)
    }
}
impl From<QueryProgramSupportRecord> for QueryObligationRecord {
    fn from(record: QueryProgramSupportRecord) -> Self {
        Self::ProgramSupport(record)
    }
}
impl From<QueryConditionalDecisionRecord> for QueryObligationRecord {
    fn from(record: QueryConditionalDecisionRecord) -> Self {
        Self::ConditionalDecision(record)
    }
}
impl From<QueryManagedCleanupRecord> for QueryObligationRecord {
    fn from(record: QueryManagedCleanupRecord) -> Self {
        Self::ManagedCleanup(record)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryObligationFrame {
    home: HomeIdentity,
    position: u64,
    predecessor: [u8; 32],
    generation: std::num::NonZeroU64,
    record: QueryObligationRecord,
    branch: Option<DurableProductBranchIncarnation>,
    bytes: Vec<u8>,
    digest: [u8; 32],
}
impl QueryObligationFrame {
    /// Readers also admit the wider v2/v3 frames already on disk.
    pub const MAX_READ_BYTES: u64 = 4 << 20;

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub const fn position(&self) -> u64 {
        self.position
    }
    pub const fn publication_generation(&self) -> std::num::NonZeroU64 {
        self.generation
    }
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn payload_digest(&self) -> [u8; 32] {
        use sha2::Digest;
        sha2::Sha256::digest(&self.bytes).into()
    }
    pub const fn home(&self) -> HomeIdentity {
        self.home
    }
    pub const fn record(&self) -> &QueryObligationRecord {
        &self.record
    }
    pub fn readmit(bytes: &[u8]) -> Result<Self, QueryObligationDenial> {
        codec::decode(bytes).map(|(frame, _)| frame)
    }

    /// Decode old inline bytes into the same reference representation. Cold
    /// readmission externalizes the retained payloads before opening service.
    pub fn readmit_with_legacy_outputs(
        bytes: &[u8],
    ) -> Result<(Self, output_custody::LegacyOutputPayloads<'_>), QueryObligationDenial> {
        codec::decode(bytes)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QueryObligationDenial {
    UnsupportedVersion(u32),
    MalformedFrame,
    FrameTooLarge {
        bytes: usize,
        maximum: u64,
    },
    Checksum,
    ForeignHome,
    PrefixMismatch,
    IdentityExhausted,
    DuplicateProgram,
    UnrosteredProgram(CanonicalDigestId),
    StatusMismatch,
    IllegalStatusTransition,
    ObligationIdentityMismatch,
    ObligationSubjectMismatch,
    SupportUnavailable,
    UnknownObligation,
    DuplicateObligation,
    AdoptionReadmissionRequired,
    CleanupReleaseUnrecorded {
        identity: worth_foundational::facade::ManagedCleanupObligationIdentity,
    },
    ConditionalCleanupPending {
        key: [u8; 32],
        identity: worth_foundational::facade::ManagedCleanupObligationIdentity,
    },
    CleanupInconsistent {
        identity: worth_foundational::facade::ManagedCleanupObligationIdentity,
    },
    MissingOriginalInterpretationSource {
        identity: ProgramSupportObligationIdentity,
    },
    OriginalInterpretationProgramMismatch {
        identity: ProgramSupportObligationIdentity,
    },
    ManagedRunPending {
        identity: worth_foundational::facade::ManagedRunObligationIdentity,
    },
    OwnedAsyncPending {
        identity: worth_foundational::facade::OwnedAsyncObligationIdentity,
    },
    OwnedAsyncMandatory {
        identity: worth_foundational::facade::OwnedAsyncObligationIdentity,
    },
    OwnedAsyncQueuePending {
        identity: worth_foundational::facade::OwnedAsyncObligationIdentity,
    },
    OwnerUnavailable,
    StaleIncarnation,
    /// The cold route needs the witness of an ended incarnation's fold, and
    /// only covers rows that incarnation retained.
    IncarnationNotEnded,
    PublicationPending,
    PublicationNoEffect,
    PublicationGenerationMismatch,
    PublicationUnresolved,
    Storage(String),
    Execution(worth_execution::WorkCeilingDenial),
}

impl From<QueryAcceptedOutputReference> for QueryObligationRecord {
    fn from(record: QueryAcceptedOutputReference) -> Self {
        Self::AcceptedOutput(record)
    }
}

impl From<QueryResourceRecord> for QueryObligationRecord {
    fn from(record: QueryResourceRecord) -> Self {
        Self::Resource(record)
    }
}

impl From<QueryOwnedAsyncRecord> for QueryObligationRecord {
    fn from(record: QueryOwnedAsyncRecord) -> Self {
        Self::OwnedAsync(record)
    }
}

impl From<QueryManagedRunRecord> for QueryObligationRecord {
    fn from(record: QueryManagedRunRecord) -> Self {
        Self::ManagedRun(record)
    }
}

impl From<QueryOriginalOperationRecord> for QueryObligationRecord {
    fn from(record: QueryOriginalOperationRecord) -> Self {
        Self::OriginalOperation(record)
    }
}

mod denial_report;
