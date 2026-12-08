//! Issuance of committed blob references from settled custody.
use super::{BlobStageDenial, BlobStaging};

/// Immutable metadata of a blob in committed relational custody.
#[derive(Debug, Eq, PartialEq)]
pub struct BlobRef {
    object: [u8; 32],
    digest: [u8; 32],
    byte_len: u64,
}

impl BlobRef {
    /// Whether this committed reference was issued for the given staging.
    pub fn was_staged_as(&self, id: super::StagedBlobId) -> bool {
        self.object == id.object_bytes()
    }

    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    pub const fn byte_len(&self) -> u64 {
        self.byte_len
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct BlobRecord {
    pub(super) object: [u8; 32],
    pub(super) blob: CommittedBlob,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct CommittedBlob {
    pub(super) digest: [u8; 32],
    pub(super) byte_len: u64,
}

impl BlobStaging {
    #[doc(hidden)]
    pub fn observe_blob_reader_opens(&self) -> impl Fn() -> u64 + Send + Sync + use<> {
        let opens = self.reader_opens.clone();
        move || opens.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[doc(hidden)]
    pub fn note_blob_reader_open(&self) {
        let _ = self.reader_opens.try_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |count| count.checked_add(1),
        );
    }

    #[doc(hidden)]
    pub fn blob_reader_open_count(&self) -> u64 {
        self.reader_opens.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Metadata issued by a settled occurrence in this Home.
    #[doc(hidden)]
    pub fn published_references(&self, ordinal: u64) -> std::sync::Arc<[BlobRef]> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state
            .receipts
            .get(&ordinal)
            .into_iter()
            .flatten()
            .map(|record| BlobRef {
                object: record.object,
                digest: record.blob.digest,
                byte_len: record.blob.byte_len,
            })
            .collect()
    }

    /// Restore one committed field selected from checkpointed relational truth.
    /// The caller must hold the authorized branch observation that read it.
    #[doc(hidden)]
    pub fn readmit_selected_field(
        &self,
        object: [u8; 32],
        digest: [u8; 32],
        byte_len: u64,
    ) -> Result<BlobRef, BlobStageDenial> {
        let mut state = self.lock()?;
        if (object != digest && object[..16] != self.home.bytes())
            || state.leases.contains_key(&super::StagedBlobId(object))
        {
            return Err(BlobStageDenial::Unavailable);
        }
        let selected = state
            .committed
            .entry(object)
            .or_insert(CommittedBlob { digest, byte_len });
        if selected.digest != digest || selected.byte_len != byte_len {
            return Err(BlobStageDenial::Unavailable);
        }
        Ok(BlobRef {
            object,
            digest,
            byte_len,
        })
    }

    /// Readmits descriptive metadata after an authorized field selection.
    #[doc(hidden)]
    pub fn committed_reference(
        &self,
        object: [u8; 32],
        digest: [u8; 32],
        byte_len: u64,
    ) -> Result<BlobRef, BlobStageDenial> {
        let state = self.lock()?;
        let selected = state
            .committed
            .get(&object)
            .filter(|blob| blob.digest == digest && blob.byte_len == byte_len)
            .ok_or(BlobStageDenial::Unavailable)?;
        Ok(BlobRef {
            object,
            digest: selected.digest,
            byte_len: selected.byte_len,
        })
    }
}
