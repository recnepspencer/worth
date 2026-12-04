//! Owner bytes and the physical carriage of one ordered journal entry.
use super::{chunks, frame, AdmittedRecordPlacementPolicy, PhysicalMutationDeadline};

/// One requested publication at `position`, which must be the head plus one.
pub struct OrderedJournalPublication {
    pub(super) position: u64,
    pub(super) payload: Vec<u8>,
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
            .and_then(|bytes| bytes.checked_add(frame::MAXIMUM_HEADER_BYTES as u64))
            .ok_or(worth_execution::WorkCeilingDenial::Admission(
                worth_execution::LeaseDenial::ChargedBytesOverflow,
            ))?;
        let input_memory = request.reserve_retained_memory(bytes)?;
        Ok(Self {
            position,
            payload: payload.to_vec(),
            chunked: None,
            placement,
            deadline,
            input_memory,
        })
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
            payload,
            chunked: None,
            placement,
            deadline,
            input_memory: None,
        }
    }
}
