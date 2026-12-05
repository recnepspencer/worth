//! Owner bytes and the physical carriage of one ordered journal entry.
use super::{chunks, AdmittedRecordPlacementPolicy, PhysicalMutationDeadline};
use worth_store_ordered_journal::facade::MAXIMUM_HEADER_BYTES;

/// One requested publication at `position`, which must be the head plus one.
pub struct OrderedJournalPublication {
    pub(super) position: u64,
    pub(super) payload: JournalPublicationBytes,
    pub(super) chunked: Option<chunks::ChunkedPayload>,
    pub(super) placement: AdmittedRecordPlacementPolicy,
    pub(super) deadline: PhysicalMutationDeadline,
    pub(super) input_memory: Option<worth_execution::ExecutionMemoryReservation>,
}

impl OrderedJournalPublication {
    /// Admit both the input and the framed copy held through journal settlement.
    pub fn new_for_request(
        position: u64,
        payload: &[u8],
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, worth_execution::WorkCeilingDenial> {
        let bytes = (payload.len() as u64)
            .checked_mul(2)
            .and_then(|bytes| bytes.checked_add(MAXIMUM_HEADER_BYTES as u64))
            .ok_or(worth_execution::WorkCeilingDenial::Admission(
                worth_execution::LeaseDenial::ChargedBytesOverflow,
            ))?;
        let input_memory = request.reserve_retained_memory(bytes)?;
        Ok(Self {
            position,
            payload: JournalPublicationBytes::Owned(payload.to_vec()),
            chunked: None,
            placement,
            deadline,
            input_memory,
        })
    }

    /// Lend the encoder's immutable allocation through journal settlement.
    /// Chunk staging copies only the current physical record from it.
    pub fn from_immutable_bytes(
        position: u64,
        payload: worth_execution::ExecutionImmutableBytes,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Self {
        Self {
            position,
            payload: JournalPublicationBytes::Immutable(payload),
            chunked: None,
            placement,
            deadline,
            input_memory: None,
        }
    }

    pub(super) fn payload_identity(&self) -> (u64, [u8; 32]) {
        use sha2::{Digest, Sha256};
        match self.chunked {
            Some(chunked) => (chunked.payload_bytes, chunked.digest),
            None => (
                self.payload.len() as u64,
                Sha256::digest(&self.payload).into(),
            ),
        }
    }

    /// Carries the encoder's original input charge until actual settlement.
    pub fn with_input_memory(
        mut self,
        memory: worth_execution::ExecutionMemoryReservation,
    ) -> Self {
        self.input_memory = Some(memory);
        self
    }
    pub fn new(
        position: u64,
        payload: Vec<u8>,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Self {
        Self {
            position,
            payload: JournalPublicationBytes::Owned(payload),
            chunked: None,
            placement,
            deadline,
            input_memory: None,
        }
    }
}

/// The bytes remain with their original funding until the last owner drops.
pub(super) enum JournalPublicationBytes {
    Owned(Vec<u8>),
    Immutable(worth_execution::ExecutionImmutableBytes),
}

impl std::ops::Deref for JournalPublicationBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Immutable(bytes) => bytes.bytes(),
        }
    }
}

impl AsRef<[u8]> for JournalPublicationBytes {
    fn as_ref(&self) -> &[u8] {
        self
    }
}
