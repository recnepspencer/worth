//! The custody of one new member's bytes on their way into a record batch.
//!
//! Owned bytes move into the batch. Shared bytes are another handle on an
//! allocation some other owner admitted and still observes: the batch streams
//! them, and durable preparation materializes exactly one batch at a time.
//! Both write the same record bytes, so the batch's canonical payload digest
//! does not depend on custody.

use worth_execution::ExecutionImmutableBytes;

use crate::physical_runtime::{
    RecordAppendBatchBuilder, RecordWriteSource, RecordWriteSourceError,
};

pub(super) enum MemberPayload {
    Owned(Vec<u8>),
    Shared(SharedMemberSource),
}

impl MemberPayload {
    pub(super) fn shared(bytes: ExecutionImmutableBytes) -> Self {
        Self::Shared(SharedMemberSource { bytes, read: 0 })
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Owned(bytes) => bytes.len(),
            Self::Shared(source) => source.bytes.len(),
        }
    }

    /// Appends this payload as the batch's next record without copying it.
    pub(super) fn append_to(self, builder: RecordAppendBatchBuilder) -> RecordAppendBatchBuilder {
        match self {
            Self::Owned(bytes) => builder.push_owned(bytes),
            Self::Shared(source) => builder.push_source(source),
        }
    }
}

/// Reads one shared member exactly once, front to back.
pub(super) struct SharedMemberSource {
    bytes: ExecutionImmutableBytes,
    read: usize,
}

impl RecordWriteSource for SharedMemberSource {
    fn declared_length(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_next(&mut self, target: &mut [u8]) -> Result<usize, RecordWriteSourceError> {
        let rest = &self.bytes[self.read..];
        let count = rest.len().min(target.len());
        target[..count].copy_from_slice(&rest[..count]);
        self.read += count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn shared(bytes: &[u8]) -> ExecutionImmutableBytes {
        ExecutionImmutableBytes::from_external_bytes(Arc::new(bytes.into()))
    }

    #[test]
    fn shared_source_streams_every_byte_once_in_order() {
        let bytes = (0..10_000u32).map(|at| at as u8).collect::<Vec<_>>();
        let mut source = SharedMemberSource {
            bytes: shared(&bytes),
            read: 0,
        };
        assert_eq!(source.declared_length(), bytes.len() as u64);
        let mut streamed = Vec::new();
        let mut window = [0; 4093];
        loop {
            let count = source.read_next(&mut window).unwrap();
            if count == 0 {
                break;
            }
            streamed.extend_from_slice(&window[..count]);
        }
        assert_eq!(streamed, bytes);
        assert_eq!(source.read_next(&mut window).unwrap(), 0);
    }

    #[test]
    fn owned_and_shared_custody_admit_one_content_identity() {
        use super::super::admission::AdmittedMembers;
        use super::super::batch_capacity::BatchCapacity;
        use super::super::wal_bytes::MemberWalBudget;
        use crate::physical_runtime::{AnchoredRecordMember as Member, AnchoredRecordName};
        use sha2::{Digest, Sha256};

        let capacity = BatchCapacity {
            records: 10,
            bytes: u64::MAX,
            extents: 10,
            extent_threshold: 4096,
            wal: MemberWalBudget::new(16 << 20, 16384, 1),
        };
        let (plain, index) = (vec![3; 6000], vec![4; 97]);
        let key = |bytes: &[u8]| <[u8; 32]>::from(Sha256::digest(bytes));
        let owned = vec![
            Member::New {
                key: key(&plain),
                bytes: plain.clone(),
            },
            Member::NewIsolated {
                key: key(&index),
                bytes: index.clone(),
            },
        ];
        let shared_members = vec![
            Member::Shared {
                key: key(&plain),
                bytes: shared(&plain),
            },
            Member::SharedIsolated {
                key: key(&index),
                bytes: shared(&index),
            },
        ];
        let owned = AdmittedMembers::admit(owned, capacity).unwrap();
        let shared_members = AdmittedMembers::admit(shared_members, capacity).unwrap();
        let name = AnchoredRecordName::new("home.checkpoint").unwrap();
        assert_eq!(
            shared_members.content_digest(name, 3, [8; 32]),
            owned.content_digest(name, 3, [8; 32]),
        );
        assert!(shared_members.contents().eq(owned.contents()));

        // A shared member is held to its key exactly as an owned one is.
        let forged = vec![Member::Shared {
            key: key(&index),
            bytes: shared(&plain),
        }];
        assert!(matches!(
            AdmittedMembers::admit(forged, capacity),
            Err(
                crate::physical_runtime::AnchoredRecordPublicationFailure::MemberKeyMismatch {
                    index: 0
                }
            )
        ));
    }

    #[test]
    fn shared_payload_holds_the_owner_allocation_instead_of_a_copy() {
        let bytes = shared(&[7; 4096]);
        let payload = MemberPayload::shared(bytes.clone());
        let MemberPayload::Shared(source) = &payload else {
            panic!("shared custody");
        };
        assert_eq!(payload.len(), 4096);
        assert!(std::ptr::eq(source.bytes.bytes(), bytes.bytes()));
    }
}
