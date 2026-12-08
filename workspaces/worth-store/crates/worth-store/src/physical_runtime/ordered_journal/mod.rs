//! Ordered journals: named, position-keyed sequences of opaque owner
//! artifacts that one Store home makes durable. Relational's canonical commits
//! and its branch transitions are two such journals, each with its own
//! contiguous sequence under its own root anchor.
//!
//! Store treats each payload as opaque owner bytes. A publication is admitted
//! only at its journal's next position, writes one journal record and advances
//! that journal's root anchor in the same root generation, so the commit point
//! is the durable selection of that root. Positions are the attempt identity:
//! after recovery, `resolve` answers from durable state alone.
//!
//! The journal name is bound everywhere a record is reached: the record frame
//! carries it, every header read (head, spine step, payload read) requires it,
//! and the idempotency material includes it. A record read under another
//! journal's name is damage, never an entry.

use std::collections::BTreeMap;

use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationDeadline,
    PhysicalMutationIdempotencyIssuanceDenial, PhysicalMutationPreparationRefusal,
    PhysicalReadProtectionDenial, PhysicalRecordId, RecordReadError, RecordStreamFailure,
    ServingPhysicalRuntime,
};

mod bounded_prefix;
mod chunks;
mod growth;
pub(in crate::physical_runtime) use growth::JournalGrowthTally;
pub use growth::OrderedJournalGrowth;
mod lookup;
mod payload_stream;
mod selected_read;
pub use payload_stream::OrderedJournalPayloadStream;
mod publication;
mod publication_cause;
mod publication_input;
pub(in crate::physical_runtime) use publication::JournalPublicationShared;
pub use publication::*;
pub use publication_input::{OrderedJournalPublication, OrderedJournalTailAppend};

use worth_store_ordered_journal::facade::{JournalHeadMemo, OrderedJournalName};

/// One durable journal entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderedJournalEntry {
    position: u64,
    record: PhysicalRecordId,
    payload_sha256: [u8; 32],
    payload_bytes: u64,
}

impl OrderedJournalEntry {
    pub const fn position(&self) -> u64 {
        self.position
    }
    pub const fn record(&self) -> PhysicalRecordId {
        self.record
    }
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.payload_sha256
    }
    pub const fn payload_bytes(&self) -> u64 {
        self.payload_bytes
    }
}

/// The owner payload of one entry, verified against its recorded digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderedJournalPayload {
    entry: OrderedJournalEntry,
    bytes: Vec<u8>,
}

impl OrderedJournalPayload {
    pub const fn entry(&self) -> OrderedJournalEntry {
        self.entry
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// What durable state says about a position and payload digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderedJournalResolution {
    /// The journal holds this position with this payload.
    Committed(OrderedJournalEntry),
    /// The journal's head is below this position; nothing was committed there.
    NotCommitted { head: u64 },
    /// The position holds a different payload.
    Conflict(OrderedJournalEntry),
    /// A publication of this position to this journal has an indeterminate
    /// fate in this runtime incarnation. Recovery establishes it; nothing else
    /// may.
    Unresolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderedJournalPublished {
    /// This call made the entry durable.
    Committed(OrderedJournalEntry),
    /// The identical entry was already durable; nothing was written.
    AlreadyCommitted(OrderedJournalEntry),
}

impl OrderedJournalPublished {
    pub const fn entry(&self) -> OrderedJournalEntry {
        match self {
            Self::Committed(entry) | Self::AlreadyCommitted(entry) => *entry,
        }
    }
}

/// Journal admission or publication failure. OwnedPublication retains stopped
/// custody and actual optional physical facts, including a known committed
/// entry when later settlement failed; inspect that custody before classifying fate.
#[non_exhaustive]
pub enum OrderedJournalPublicationFailure {
    OwnedStart(Box<OrderedJournalOperationFailure>),
    OwnedPublication(Box<OrderedJournalPublicationFailureCustody>),
    EmptyPayload,
    /// The position is not the head plus one. No effect.
    PositionGap {
        head: u64,
        requested: u64,
    },
    /// The position already holds a different payload. No effect.
    PositionConflict(OrderedJournalEntry),
    /// The journal's first entry needs an anchor and the root's anchor table
    /// is full. No effect.
    AnchorTableFull,
    /// An earlier publication to this journal has an indeterminate fate;
    /// recovery must establish it before the journal admits another. No
    /// effect.
    Unresolved {
        position: u64,
    },
    /// The journal record could not form an admissible batch. No effect.
    Batch(crate::physical_runtime::RecordAppendDenial),
    Idempotency(PhysicalMutationIdempotencyIssuanceDenial),
    /// Physical preparation refused before any WAL effect.
    Preparation(PhysicalMutationPreparationRefusal),
    ProvenNoEffect(crate::physical_runtime::ProvenNoEffectPhysicalMutation),
    /// The publication may or may not be durable.
    Indeterminate(crate::physical_runtime::IndeterminatePhysicalMutation),
    /// The mutation completed but did not report exactly one record. It may
    /// be durable; `resolve` establishes its fate after reopen.
    CompletedWithoutRecord,
    /// Reading the current head failed before any effect.
    Read(OrderedJournalReadFailure),
    /// Entries staged ahead of this publication were not published, so this
    /// publication, which follows them in WAL order, was not written. No
    /// effect.
    StagedPredecessor,
}

impl OrderedJournalPublicationFailure {
    /// Returns the original request stop when the journal can prove this call
    /// never submitted a mutation.
    pub fn request_stop_before_submission(&self) -> Option<worth_execution::MapKernelStop> {
        let cause = match self {
            Self::OwnedStart(cause) => cause.as_ref(),
            Self::OwnedPublication(custody)
                if matches!(
                    custody.cause(),
                    OrderedJournalOperationFailure::OriginalRequestStopped(_)
                ) && custody.observe().mutation_identity().is_none() =>
            {
                custody.cause()
            }
            _ => return None,
        };
        match cause {
            OrderedJournalOperationFailure::OriginalRequestStopped(stop) => Some(*stop),
            _ => None,
        }
    }
}

impl std::fmt::Debug for OrderedJournalPublicationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OwnedStart(cause) => f.debug_tuple("OwnedStart").field(cause).finish(),
            Self::OwnedPublication(cause) => {
                f.debug_tuple("OwnedPublication").field(cause).finish()
            }
            Self::EmptyPayload => f.write_str("EmptyPayload"),
            Self::PositionGap { head, requested } => f
                .debug_struct("PositionGap")
                .field("head", head)
                .field("requested", requested)
                .finish(),
            Self::PositionConflict(entry) => {
                f.debug_tuple("PositionConflict").field(entry).finish()
            }
            Self::AnchorTableFull => f.write_str("AnchorTableFull"),
            Self::Unresolved { position } => f
                .debug_struct("Unresolved")
                .field("position", position)
                .finish(),
            Self::Batch(denial) => f.debug_tuple("Batch").field(denial).finish(),
            Self::Idempotency(_) => f.write_str("Idempotency"),
            Self::Preparation(refusal) => f.debug_tuple("Preparation").field(refusal).finish(),
            Self::ProvenNoEffect(fate) => f
                .debug_struct("ProvenNoEffect")
                .field("cause", &fate.cause())
                .finish(),
            Self::Indeterminate(fate) => f
                .debug_struct("Indeterminate")
                .field("stage", &fate.stage())
                .finish(),
            Self::CompletedWithoutRecord => f.write_str("CompletedWithoutRecord"),
            Self::Read(failure) => f.debug_tuple("Read").field(failure).finish(),
            Self::StagedPredecessor => f.write_str("StagedPredecessor"),
        }
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum OrderedJournalReadFailure {
    EmptyReadBuffer,
    PreviouslyRefused,
    ForeignReader,
    Execution(worth_execution::WorkCeilingDenial),
    Protection(PhysicalReadProtectionDenial),
    Open(RecordReadError),
    Stream(RecordStreamFailure),
    /// A journal record failed frame, linkage or digest validation.
    Damaged,
    /// The position is beyond the journal head.
    NotFound {
        head: u64,
    },
    /// The payload exceeds the caller's limit.
    LimitExceeded {
        payload_bytes: u64,
    },
}

impl From<worth_store_ordered_journal::facade::FundedJournalFrameDenial>
    for OrderedJournalReadFailure
{
    fn from(denial: worth_store_ordered_journal::facade::FundedJournalFrameDenial) -> Self {
        use worth_store_ordered_journal::facade::FundedJournalFrameDenial;
        match denial {
            FundedJournalFrameDenial::Damaged => Self::Damaged,
            FundedJournalFrameDenial::Execution(cause) => Self::Execution(cause),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderedJournalDenial {
    Shutdown(crate::physical_runtime::ShutdownFenceDenial),
    Unregistered,
    ServingRequiresInspection,
}

/// One short-lock owned publication phase serializes journals and remembers the
/// inclusive position range of any publication whose fate is indeterminate
/// until the runtime is reopened. Other journals stay publishable: an
/// unresolved range orders only its own journal.
#[derive(Default)]
pub(in crate::physical_runtime) struct OrderedJournalState {
    unresolved: BTreeMap<OrderedJournalName, std::ops::RangeInclusive<u64>>,
    admitting: bool,
    admitting_done: std::sync::Arc<std::sync::Condvar>,
    /// Writers currently waiting in `admit_home_writer` for the writer lock.
    writer_waiters: usize,
    active: Option<std::sync::Weak<JournalPublicationShared>>,
    /// Entries staged to ride in the next admitted writer's WAL member.
    staged: Vec<publication::StagedJournalEntry>,
    /// Staged entries a writer took and has not yet settled.
    in_flight: Option<publication::StagedInFlight>,
    /// Owners publish each entry as its own WAL member.
    coalescing_disabled: bool,
    stage_sealed_for_close: bool,
    /// Concurrent bundle publications' WAL group commit cohorts.
    group_commit: std::sync::Arc<publication::GroupCommitCoordinator>,
    pub(in crate::physical_runtime) growth: std::sync::Arc<JournalGrowthTally>,
    heads: JournalHeadMemo,
}

impl std::fmt::Debug for OrderedJournalState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrderedJournalState")
            .field("unresolved", &self.unresolved)
            .field("admitting", &self.admitting)
            .field("staged", &self.staged.len())
            .field("in_flight", &self.in_flight)
            .finish_non_exhaustive()
    }
}

impl OrderedJournalState {
    pub(in crate::physical_runtime) fn mark_unresolved_position(
        &mut self,
        journal: OrderedJournalName,
        position: u64,
    ) {
        self.unresolved
            .entry(journal)
            .and_modify(|range| {
                let start = (*range.start()).min(position);
                let end = (*range.end()).max(position);
                *range = start..=end;
            })
            .or_insert(position..=position);
    }

    pub(in crate::physical_runtime) fn unresolved_first(
        &self,
        journal: OrderedJournalName,
    ) -> Option<u64> {
        self.unresolved.get(&journal).map(|range| *range.start())
    }
}

/// Borrowed access to one of the home's ordered journals.
pub struct OrderedJournal<'runtime> {
    runtime: &'runtime ServingPhysicalRuntime,
    name: OrderedJournalName,
}

impl<'runtime> OrderedJournal<'runtime> {
    pub(in crate::physical_runtime) const fn new(
        runtime: &'runtime ServingPhysicalRuntime,
        name: OrderedJournalName,
    ) -> Self {
        Self { runtime, name }
    }

    pub const fn name(&self) -> OrderedJournalName {
        self.name
    }
}
