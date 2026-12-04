//! The leading attempt binding and redo length in one WAL member payload.
use crate::physical_runtime::durability::AllocatedPhysicalMutationAttemptBinding;
use crate::physical_runtime::CanonicalRedoRecords;

const LENGTH_BYTES: usize = 8;
const BINDING_BYTES: usize = AllocatedPhysicalMutationAttemptBinding::PERSISTED_BYTES;
const REDO_LENGTH_START: usize = LENGTH_BYTES + BINDING_BYTES;
const REDO_START: usize = REDO_LENGTH_START + LENGTH_BYTES;

pub(super) struct MemberPayloadPrefix<'a>(&'a mut Vec<u8>);

impl<'a> MemberPayloadPrefix<'a> {
    pub(super) fn reserve(target: &'a mut Vec<u8>) -> Self {
        debug_assert!(target.is_empty());
        target.resize(REDO_START, 0);
        Self(target)
    }

    pub(super) fn payload(&mut self) -> &mut Vec<u8> {
        self.0
    }

    pub(super) fn seal(
        self,
        binding: &AllocatedPhysicalMutationAttemptBinding,
        redo: &CanonicalRedoRecords,
    ) -> &'a [u8] {
        let target = self.0;
        target[..LENGTH_BYTES].copy_from_slice(&(BINDING_BYTES as u64).to_le_bytes());
        binding.write_persisted(&mut target[LENGTH_BYTES..REDO_LENGTH_START]);
        target[REDO_LENGTH_START..REDO_START]
            .copy_from_slice(&(redo.encoded_bytes() as u64).to_le_bytes());
        debug_assert_eq!(target.len() - REDO_START, redo.encoded_bytes());
        target
    }
}
