//! Publishing one anchored value with its members.
//!
//! Phases, in order: admission of the request (payload, member keys and
//! sizes), reading the current anchor and value (identical retry, generation,
//! anchor table, carried membership), planning every batch, and only then the
//! effects: new member batches, each its own durable root generation, and
//! finally the anchored record with its anchor advance, the single commit
//! point. Every refusal before the first member batch has no effect.

use sha2::{Digest, Sha256};

use super::frame::AnchoredRecordHeader;
use super::{
    AnchoredRecordMember, AnchoredRecordMemberLocator, AnchoredRecordMembership,
    AnchoredRecordName, AnchoredRecordPublicationFailure, AnchoredRecordVersion, AnchoredRecords,
};
use crate::physical_runtime::record_serving::DurableRecordAppendFailure;
use crate::physical_runtime::{AdmittedRecordPlacementPolicy, PhysicalMutationDeadline};

pub(super) mod admission;
mod batch_capacity;
pub(in crate::physical_runtime) use batch_capacity::WAL_SEGMENT_SHARE_DIVISOR;
mod current;
mod member_payload;
mod member_writes;
pub(super) mod operation;
mod release_basis;
pub(in crate::physical_runtime) mod step_custody;
mod wal_bytes;

type Failure = AnchoredRecordPublicationFailure;

/// One requested replacement: the value at `expected_generation` (zero when
/// the record is absent) becomes `payload` with `members` at the next
/// generation.
pub struct AnchoredRecordPublication {
    name: AnchoredRecordName,
    expected_generation: u64,
    payload: Vec<u8>,
    members: Vec<AnchoredRecordMember>,
    placement: AdmittedRecordPlacementPolicy,
    deadline: PhysicalMutationDeadline,
    payload_memory: Option<worth_execution::ExecutionMemoryReservation>,
    /// Set only by the staging door; see `staging`.
    staging: Option<super::staging::StagingRole>,
}

impl AnchoredRecordPublication {
    /// A value with no members.
    pub fn new(
        name: AnchoredRecordName,
        expected_generation: u64,
        payload: Vec<u8>,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Self {
        Self {
            name,
            expected_generation,
            payload,
            members: Vec::new(),
            placement,
            deadline,
            payload_memory: None,
            staging: None,
        }
    }

    /// Admit this independent payload copy before growth. The same grant moves
    /// with the actual payload through publication planning and interruption.
    pub fn new_for_request(
        name: AnchoredRecordName,
        expected_generation: u64,
        payload: &[u8],
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, worth_execution::WorkCeilingDenial> {
        let bytes = payload.len() as u64;
        let payload_memory = request.reserve_retained_memory(bytes)?;
        let payload = payload.to_vec();
        Ok(Self {
            name,
            expected_generation,
            payload,
            members: Vec::new(),
            placement,
            deadline,
            payload_memory,
            staging: None,
        })
    }

    /// The value's members, in the order the value lists them.
    pub fn with_members(mut self, members: Vec<AnchoredRecordMember>) -> Self {
        self.members = members;
        self
    }

    pub(super) const fn name(&self) -> AnchoredRecordName {
        self.name
    }

    pub(super) const fn expected_generation(&self) -> u64 {
        self.expected_generation
    }

    pub(super) fn with_staging_role(mut self, role: super::staging::StagingRole) -> Self {
        self.staging = Some(role);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnchoredRecordPublished {
    /// This call made the value durable.
    Published(AnchoredRecordMembership),
    /// The identical value and member contents were already durable at the
    /// requested generation; nothing was written.
    AlreadyPublished(AnchoredRecordMembership),
}

impl AnchoredRecordPublished {
    pub const fn membership(&self) -> &AnchoredRecordMembership {
        match self {
            Self::Published(membership) | Self::AlreadyPublished(membership) => membership,
        }
    }
    pub const fn version(&self) -> AnchoredRecordVersion {
        self.membership().version
    }
    /// Every member's locator, in the caller's order.
    pub fn members(&self) -> &[AnchoredRecordMemberLocator] {
        &self.membership().members
    }
}

impl AnchoredRecords<'_> {
    /// Drives the same owned phases using this door's existing Signal deadline.
    /// Admission hashes input and may read the selected record; each pending
    /// phase waits only for its current ordinary managed append.
    pub fn publish(
        &self,
        publication: AnchoredRecordPublication,
    ) -> Result<AnchoredRecordPublished, Failure> {
        self.publish_observing(publication, None)
    }

    /// `publish`, observing the caller's interruption at every phase.
    pub(super) fn publish_observing(
        &self,
        publication: AnchoredRecordPublication,
        interruption: Option<std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<AnchoredRecordPublished, Failure> {
        use operation::AnchoredRecordPublicationStart as Start;
        let operation = match self.admit_publication(publication, interruption) {
            Start::Ready {
                operation,
                recovery: _recovery,
            } => operation,
            Start::AlreadyPublished(receipt) => return Ok(receipt),
            Start::Refused(cause) => return Err(refusal_to_publication_failure(cause)),
        };
        self.drive_to_completion(operation)
    }

    pub(super) fn drive_to_completion(
        &self,
        mut operation: operation::AnchoredRecordPublicationOperation,
    ) -> Result<AnchoredRecordPublished, Failure> {
        use operation::AnchoredRecordPublicationStep as Step;
        loop {
            match operation.drive(self, None) {
                Step::Pending(pending) => {
                    let step = pending.shared.state().accepted.clone();
                    if let Some(step) = step {
                        step.wait();
                    }
                    operation = pending;
                }
                Step::Ready(ready) => operation = ready,
                Step::Completed(receipt) => return Ok(receipt),
                Step::Failed(failure) => return Err(failure.into_publication_failure()),
            }
        }
    }
}

pub(super) fn refusal_to_publication_failure(
    cause: operation::AnchoredRecordOperationFailure,
) -> Failure {
    use operation::AnchoredRecordOperationFailure as Cause;
    match cause {
        Cause::Publication(failure) => failure,
        Cause::Busy => Failure::PublicationBusy,
        Cause::OriginalRequestStopped(stop) => Failure::Interrupted(stop),
        _ => Failure::Unresolved,
    }
}

/// This door's name for each anchored-append failure.
fn door_failure(failure: DurableRecordAppendFailure) -> Failure {
    match failure {
        DurableRecordAppendFailure::Batch(denial) => Failure::Batch(denial),
        DurableRecordAppendFailure::Idempotency(denial) => Failure::Idempotency(denial),
        DurableRecordAppendFailure::Preparation(outcome) => Failure::Preparation(outcome),
        DurableRecordAppendFailure::ProvenNoEffect(fate) => Failure::ProvenNoEffect(fate),
        DurableRecordAppendFailure::Indeterminate(fate) => Failure::Indeterminate(fate),
        DurableRecordAppendFailure::CompletedWithoutRecords => Failure::CompletedWithoutRecord,
    }
}

/// Idempotency material of the anchored record, domain-separated from the
/// journal's and the members': a retry of the same record bytes at the same
/// generation in one runtime incarnation resolves to the original attempt;
/// different bytes, or another incarnation, are a new attempt. After a
/// reopen, durable state (the anchor) answers a retry, never an earlier
/// incarnation's binding, whose fate may still read as unresolved.
fn material(
    name: AnchoredRecordName,
    generation: u64,
    record_sha256: [u8; 32],
    incarnation: u64,
) -> [u8; 32] {
    let mut sha = Sha256::new();
    sha.update(b"worth.store.anchored-record.publication.v2");
    sha.update(incarnation.to_le_bytes());
    sha.update([name.as_str().len() as u8]);
    sha.update(name.as_str().as_bytes());
    sha.update(generation.to_le_bytes());
    sha.update(record_sha256);
    sha.finalize().into()
}
