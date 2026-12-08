//! Staging-lease retirement follows the fate of the committing WAL member.
use super::super::GlobalRelationalWorld;
use super::{
    reference::{BlobRecord, CommittedBlob},
    AttemptStagingGuard, BlobAttachment, BlobStageDenial, LeasePhase, StagedBlobId,
};
use crate::head_move::WorldHeadMoveFate;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_foundational::time::MonotonicInstant;

/// The exclusive claim on the staged objects included in one publication.
#[must_use = "settle the promotion with the committing member's fate"]
pub struct BlobPromotion {
    owner: Arc<GlobalRelationalWorld>,
    entries: BTreeMap<StagedBlobId, BlobRecord>,
    attempt_leases: Vec<AttemptStagingGuard>,
}

impl std::fmt::Debug for BlobPromotion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BlobPromotion")
            .field("count", &self.entries.len())
            .finish()
    }
}

impl GlobalRelationalWorld {
    /// Claims the already-authorized attachments under the custody lock.
    /// A failure leaves the entire group staged.
    #[doc(hidden)]
    pub fn claim_blob_promotion(
        self: &Arc<Self>,
        attachments: &[BlobAttachment],
        now: MonotonicInstant,
    ) -> Result<BlobPromotion, BlobStageDenial> {
        let mut state = self.blob_staging().lock()?;
        let mut entries = BTreeMap::new();
        for attachment in attachments {
            let id = attachment.id;
            let lease = state
                .leases
                .get(&id)
                .filter(|lease| lease.is_available(attachment.principal, now))
                .ok_or(BlobStageDenial::Unavailable)?;
            if !matches!(lease.phase, LeasePhase::Ready(digest) if digest == attachment.digest)
                || lease.bytes != attachment.byte_len
                || entries
                    .insert(
                        id,
                        BlobRecord {
                            object: attachment.object,
                            blob: CommittedBlob {
                                digest: attachment.digest,
                                byte_len: attachment.byte_len,
                            },
                        },
                    )
                    .is_some()
            {
                return Err(BlobStageDenial::Unavailable);
            }
        }
        for (&id, blob) in &entries {
            state.leases.get_mut(&id).expect("admitted staging").phase =
                LeasePhase::Publishing(blob.blob.digest);
        }
        Ok(BlobPromotion {
            owner: Arc::clone(self),
            entries,
            attempt_leases: Vec::new(),
        })
    }
}

impl BlobPromotion {
    /// Retains the owner that can confirm the references after publication.
    #[doc(hidden)]
    pub fn publication_source(&self) -> Arc<GlobalRelationalWorld> {
        Arc::clone(&self.owner)
    }

    /// Joins independently claimed leases that share one World publication.
    pub fn join(&mut self, mut member: Self) {
        assert!(
            Arc::ptr_eq(&self.owner, &member.owner),
            "one publication has one blob custody owner"
        );
        self.entries.append(&mut member.entries);
        self.attempt_leases.append(&mut member.attempt_leases);
    }

    /// Bounded metadata for the enclosing canonical application receipt.
    #[doc(hidden)]
    pub fn receipt_entry(&self) -> Vec<u8> {
        let mut encoded = Vec::with_capacity(4 + 72 * self.entries.len());
        self.entry(&mut encoded);
        encoded
    }

    /// Transfers attempt-owned leases through the durable publication decision.
    #[doc(hidden)]
    pub fn retain_attempt_leases(&mut self, leases: Vec<AttemptStagingGuard>) {
        self.attempt_leases = leases;
    }

    pub(crate) fn entry(&self, output: &mut Vec<u8>) {
        let records = self.records();
        output.extend((records.len() as u32).to_le_bytes());
        for (object, blob) in records {
            output.extend(object);
            output.extend(blob.digest);
            output.extend(blob.byte_len.to_le_bytes());
        }
    }

    fn records(&self) -> BTreeMap<[u8; 32], CommittedBlob> {
        self.entries
            .values()
            .map(|record| (record.object, record.blob))
            .collect()
    }

    pub(crate) fn settle(mut self, ordinal: u64, fate: WorldHeadMoveFate) {
        let Ok(mut state) = self.owner.blob_staging().state.lock() else {
            return;
        };
        match fate {
            WorldHeadMoveFate::Published => {
                let records = self.records();
                for (id, _) in std::mem::take(&mut self.entries) {
                    state.retire(id);
                }
                state
                    .committed
                    .extend(records.iter().map(|(&object, &blob)| (object, blob)));
                state.receipts.insert(
                    ordinal,
                    records
                        .into_iter()
                        .map(|(object, blob)| BlobRecord { object, blob })
                        .collect(),
                );
            }
            WorldHeadMoveFate::ProvenNoEffect => {
                drop(state);
                self.abandon();
            }
            WorldHeadMoveFate::Unresolved => {
                state.unresolved = true;
                self.entries.clear();
            }
        }
    }

    fn abandon(&mut self) {
        if let Ok(mut state) = self.owner.blob_staging().state.lock() {
            for (id, blob) in std::mem::take(&mut self.entries) {
                let lease = state.leases.get_mut(&id).expect("publishing staging");
                assert!(
                    matches!(lease.phase, LeasePhase::Publishing(digest) if digest == blob.blob.digest)
                );
                lease.phase = LeasePhase::Ready(blob.blob.digest);
            }
        }
    }
}

impl Drop for BlobPromotion {
    fn drop(&mut self) {
        if !self.entries.is_empty() {
            self.abandon();
        }
    }
}
