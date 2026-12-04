//! Large payloads stage as ordinary immutable Store records. A journal can
//! reach those records only through the manifest selected by its next anchor.
//! A failed chunk append may leave physical records, but submits no journal
//! manifest and never advances the commit position.

use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_store_physical_format::PersistedRecordIdentity;

use super::{
    OrderedJournal, OrderedJournalBundleFailure as Bundle, OrderedJournalName,
    OrderedJournalPublication, OrderedJournalPublicationFailure as Failure,
    OrderedJournalResolution,
};
use crate::physical_runtime::record_serving::{
    DurableRecordAppend, DurableRecordAppendFailure, PreparedDurableRecordAppend,
};
use crate::physical_runtime::{
    PhysicalMutationAdmissionDisposition, PhysicalMutationOutcome, RecordAppendBatch,
    RecordAppendDenial, ServingPhysicalRuntime,
};

mod checkpoint;
mod read;
pub(super) use read::ChunkRead;

pub(super) const LOCATOR_BYTES: usize = 16 + 8 + 8;

#[derive(Clone, Copy)]
pub(super) struct ChunkedPayload {
    pub(super) count: u32,
    pub(super) payload_bytes: u64,
    pub(super) digest: [u8; 32],
}

pub(super) struct ChunkLocator {
    pub(super) record: PersistedRecordIdentity,
    pub(super) bytes: u64,
}

impl ChunkLocator {
    fn encode(self, manifest: &mut Vec<u8>) {
        manifest.extend_from_slice(&self.record.allocation_epoch());
        manifest.extend_from_slice(&self.record.ordinal().to_le_bytes());
        manifest.extend_from_slice(&self.bytes.to_le_bytes());
    }

    pub(super) fn decode(bytes: [u8; LOCATOR_BYTES]) -> Option<Self> {
        let epoch = bytes[..16].try_into().ok()?;
        let ordinal = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
        let bytes = u64::from_le_bytes(bytes[24..].try_into().ok()?);
        Some(Self {
            record: PersistedRecordIdentity::new(epoch, ordinal)?,
            bytes,
        })
    }
}

pub(super) fn stage(
    runtime: &ServingPhysicalRuntime,
    journal: OrderedJournalName,
    publication: &mut OrderedJournalPublication,
    digest: [u8; 32],
    interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
) -> Result<(), Bundle> {
    // An acknowledged retry goes through the ordinary bundle settlement.
    // Never issue new chunks for a position that is already held.
    let source = OrderedJournal::new(runtime, journal);
    match source
        .resolve(publication.position, digest)
        .map_err(|failure| Bundle::Journal {
            journal,
            failure: Failure::Read(failure),
        })? {
        OrderedJournalResolution::Committed(_) => return Ok(()),
        OrderedJournalResolution::Conflict(entry) => {
            return Err(Bundle::Journal {
                journal,
                failure: Failure::PositionConflict(entry),
            })
        }
        OrderedJournalResolution::Unresolved => {
            return Err(Bundle::Journal {
                journal,
                failure: Failure::Unresolved {
                    position: publication.position,
                },
            })
        }
        OrderedJournalResolution::NotCommitted { .. } => {}
    }
    let limit = runtime.ordered_journal_batch_bytes();
    // Keep a chunk within the existing WAL and prepared-mutation envelopes.
    let chunk_bytes = (limit / 4) as usize;
    let payload_bytes = publication.payload.len() as u64;
    let maximum_chunks = (limit.saturating_sub(super::frame::MAXIMUM_HEADER_BYTES as u64)
        / LOCATOR_BYTES as u64)
        .min(u64::from(u32::MAX));
    let maximum_bytes = maximum_chunks.saturating_mul(chunk_bytes as u64);
    let too_large = || {
        Bundle::Batch(RecordAppendDenial::BatchByteLimitExceeded {
            required_bytes: payload_bytes,
            maximum_bytes,
        })
    };
    if chunk_bytes == 0 || payload_bytes > maximum_bytes {
        return Err(too_large());
    }
    let count = publication.payload.len().div_ceil(chunk_bytes);
    let manifest_bytes = count.checked_mul(LOCATOR_BYTES).ok_or_else(too_large)?;
    let count = u32::try_from(count).map_err(|_| too_large())?;
    let mut manifest = Vec::with_capacity(manifest_bytes);
    let mut identity = Sha256::new_with_prefix(b"worth.store.ordered-journal.chunk.v1\0");
    identity.update(runtime.runtime_identity().get().to_le_bytes());
    identity.update(journal.as_str().as_bytes());
    identity.update(publication.position.to_le_bytes());
    identity.update(digest);
    checkpoint::reclaim_if_due(runtime, publication.deadline, interruption.as_ref())?;
    for (index, chunk) in publication.payload.chunks(chunk_bytes).enumerate() {
        let mut id = identity.clone();
        id.update((index as u64).to_le_bytes());
        let record = append(
            runtime,
            publication,
            chunk,
            id.finalize().into(),
            interruption.clone(),
        )
        .map_err(|cause| Bundle::ChunkWrite(Box::new(cause)))?;
        ChunkLocator {
            record,
            bytes: chunk.len() as u64,
        }
        .encode(&mut manifest);
        // Chunks already have durable record receipts. A physical checkpoint
        // can retire their redo while the journal head remains at its prior
        // position. Keep one WAL window even if the entry spans several.
        checkpoint::reclaim_if_due(runtime, publication.deadline, interruption.as_ref())?;
    }
    publication.payload = super::publication_input::JournalPublicationBytes::Owned(manifest);
    publication.chunked = Some(ChunkedPayload {
        count,
        payload_bytes,
        digest,
    });
    Ok(())
}

fn append(
    runtime: &ServingPhysicalRuntime,
    publication: &OrderedJournalPublication,
    chunk: &[u8],
    idempotency: [u8; 32],
    interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
) -> Result<PersistedRecordIdentity, Failure> {
    let batch = RecordAppendBatch::builder()
        .push_bytes(chunk)
        .build()
        .map_err(Failure::Batch)?;
    let prepared = DurableRecordAppend {
        batch,
        idempotency,
        placement: publication.placement,
        deadline: publication.deadline,
    }
    .prepare_with_interruption(&runtime.record_submission(), interruption)
    .map_err(append_failure)?;
    let outcome = match prepared {
        PreparedDurableRecordAppend::Terminal(fact) => fact.outcome(),
        PreparedDurableRecordAppend::Prepared(prepared)
            if prepared.disposition()
                == PhysicalMutationAdmissionDisposition::DuplicateUnresolved =>
        {
            return Err(Failure::Unresolved {
                position: publication.position,
            });
        }
        PreparedDurableRecordAppend::Prepared(prepared) => prepared
            .execute_ordered_behind_pending_publication(
                crate::physical_runtime::durability::WalCommitRequirement::StoreDefault,
            ),
    };
    match outcome {
        PhysicalMutationOutcome::Completed(done) => match done.persisted_records() {
            [record] => Ok(*record),
            _ => Err(Failure::CompletedWithoutRecord),
        },
        PhysicalMutationOutcome::ProvenNoEffect(fate) => Err(Failure::ProvenNoEffect(fate)),
        PhysicalMutationOutcome::Indeterminate(fate) => Err(Failure::Indeterminate(fate)),
    }
}

fn append_failure(failure: DurableRecordAppendFailure) -> Failure {
    match failure {
        DurableRecordAppendFailure::Batch(denial) => Failure::Batch(denial),
        DurableRecordAppendFailure::Idempotency(denial) => Failure::Idempotency(denial),
        DurableRecordAppendFailure::Preparation(refusal) => Failure::Preparation(refusal),
        DurableRecordAppendFailure::ProvenNoEffect(fate) => Failure::ProvenNoEffect(fate),
        DurableRecordAppendFailure::Indeterminate(fate) => Failure::Indeterminate(fate),
        DurableRecordAppendFailure::CompletedWithoutRecords => Failure::CompletedWithoutRecord,
    }
}
