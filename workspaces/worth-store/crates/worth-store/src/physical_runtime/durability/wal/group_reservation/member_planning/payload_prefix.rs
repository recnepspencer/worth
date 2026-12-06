//! The leading attempt binding and redo length in one WAL member payload.
//!
//! The payload starts wherever the writer's buffer ends when it is reserved
//! (after the frame header slot of an assembled frame), so every field is
//! written relative to that start.
use crate::physical_runtime::durability::AllocatedPhysicalMutationAttemptBinding;
use crate::physical_runtime::CanonicalRedoRecords;

const LENGTH_BYTES: usize = 8;
const BINDING_BYTES: usize = AllocatedPhysicalMutationAttemptBinding::PERSISTED_BYTES;
const REDO_LENGTH_START: usize = LENGTH_BYTES + BINDING_BYTES;
const REDO_START: usize = REDO_LENGTH_START + LENGTH_BYTES;

pub(super) struct MemberPayloadPrefix<'a> {
    target: &'a mut Vec<u8>,
    start: usize,
}

impl<'a> MemberPayloadPrefix<'a> {
    pub(super) fn reserve(target: &'a mut Vec<u8>) -> Self {
        let start = target.len();
        target.resize(start + REDO_START, 0);
        Self { target, start }
    }

    pub(super) fn payload(&mut self) -> &mut Vec<u8> {
        self.target
    }

    pub(super) fn seal(
        self,
        binding: &AllocatedPhysicalMutationAttemptBinding,
        redo: &CanonicalRedoRecords,
    ) {
        let prefix = &mut self.target[self.start..];
        prefix[..LENGTH_BYTES].copy_from_slice(&(BINDING_BYTES as u64).to_le_bytes());
        binding.write_persisted(&mut prefix[LENGTH_BYTES..REDO_LENGTH_START]);
        prefix[REDO_LENGTH_START..REDO_START]
            .copy_from_slice(&(redo.encoded_bytes() as u64).to_le_bytes());
        debug_assert_eq!(prefix.len() - REDO_START, redo.encoded_bytes());
    }
}
