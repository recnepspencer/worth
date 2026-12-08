//! One named-catalog edit. Every provisional record advances the scratch
//! anchor in its own WAL step. The final WAL step publishes both live index
//! roots and clears scratch, keeping only records the new roots adopt.

use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard};

use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;
use worth_store_physical_format::{PersistedRecordIdentity, RecordAnchor, RecordAnchorName};

use crate::physical_runtime::record_serving::{
    AnchoredRecordAdvance, AnchoredRecordAppend, PreparedDurableRecordAppend,
};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, CompletedPhysicalMutation, PhysicalCheckpointDeadline,
    PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome, PhysicalCheckpointRequest,
    PhysicalMutationDeadline, PhysicalMutationOutcome, PhysicalRecordReader,
    ServingPhysicalRuntime,
};

use super::super::BlobError;
use super::named_root::{
    decode_locator, encode_locator, named_catalog_anchor, read_record, NamedCatalogRoots,
};

const STAGED_PREFIX: &[u8; 8] = b"WBLBST01";
const EMPTY: &[u8; 8] = b"WBLBEM01";
pub(super) const STAGED_HEADER_BYTES: usize = STAGED_PREFIX.len() + 24;
const MAXIMUM_STAGED_RECORD_BYTES: u32 = (1 << 20) + STAGED_HEADER_BYTES as u32;

pub(super) fn named_scratch_anchor() -> RecordAnchorName {
    RecordAnchorName::new("store.named-blob-scratch").expect("static Store anchor name")
}

pub(super) struct CatalogCommit<'runtime> {
    runtime: &'runtime ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
    deadline: PhysicalMutationDeadline,
    _exclusive: MutexGuard<'runtime, ()>,
    previous_catalog: Option<RecordAnchor>,
    scratch_generation: u64,
    scratch_tip: Option<PersistedRecordIdentity>,
    empty_scratch: Option<PersistedRecordIdentity>,
    attempt: [u8; 16],
}

impl<'runtime> CatalogCommit<'runtime> {
    pub(super) fn begin(
        runtime: &'runtime ServingPhysicalRuntime,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Result<Self, BlobError> {
        let exclusive = runtime.lock_blob_index_publication();
        if runtime.named_blob_unresolved().load(Ordering::Acquire) {
            return Err(BlobError::StorageUnavailable);
        }
        let reader = open_reader(runtime)?;
        let anchors = reader.selected_record_anchors();
        let scratch = anchors.get(named_scratch_anchor());
        let mut commit = Self {
            runtime,
            placement,
            deadline,
            _exclusive: exclusive,
            previous_catalog: anchors.get(named_catalog_anchor()),
            scratch_generation: scratch.map_or(0, RecordAnchor::generation),
            scratch_tip: None,
            empty_scratch: None,
            attempt: super::super::random_nonzero_identity()
                .ok_or(BlobError::StorageUnavailable)?,
        };
        if let Some(scratch) = scratch {
            commit.recover_scratch(reader, scratch)?;
        }
        Ok(commit)
    }

    pub(super) fn reader(&self) -> Result<PhysicalRecordReader, BlobError> {
        open_reader(self.runtime)
    }

    pub(super) fn next_generation(
        &self,
    ) -> Result<worth_store_physical_format::PhysicalGeneration, BlobError> {
        let prior = self.previous_catalog.map_or(0, RecordAnchor::generation);
        prior
            .checked_add(1)
            .and_then(|next| worth_store_physical_format::PhysicalGeneration::from_raw(next).ok())
            .ok_or(BlobError::StorageUnavailable)
    }

    pub(super) fn stage(&mut self, payload: &[u8]) -> Result<PersistedRecordIdentity, BlobError> {
        let mut frame = Vec::with_capacity(STAGED_HEADER_BYTES + payload.len());
        frame.extend_from_slice(STAGED_PREFIX);
        frame.extend_from_slice(&encode_locator(self.scratch_tip.or(self.empty_scratch)));
        frame.extend_from_slice(payload);
        let next = self.scratch_advance(0, Arc::from([]))?;
        let generation = next.next_generation;
        let done = self.append(vec![frame], vec![next])?;
        let [record] = done.persisted_records() else {
            return Err(BlobError::StorageUnavailable);
        };
        self.scratch_tip = Some(*record);
        self.scratch_generation = generation;
        Ok(*record)
    }

    pub(super) fn publish(
        self,
        roots: NamedCatalogRoots,
        replaced: impl IntoIterator<Item = PersistedRecordIdentity>,
    ) -> Result<(), BlobError> {
        let previous = self.previous_catalog.map_or(0, RecordAnchor::generation);
        let mut released: Vec<_> = replaced.into_iter().collect();
        released.extend(self.previous_catalog.map(RecordAnchor::record));
        released.extend(self.empty_scratch);
        let catalog = AnchoredRecordAdvance {
            anchor: named_catalog_anchor(),
            expected_generation: previous,
            next_generation: previous
                .checked_add(1)
                .ok_or(BlobError::StorageUnavailable)?,
            record_index: 0,
            released: sorted_records(released),
        };
        let scratch = self.scratch_advance(1, Arc::from([]))?;
        self.append(vec![roots.encode(), EMPTY.to_vec()], vec![catalog, scratch])?;
        Ok(())
    }

    fn recover_scratch(
        &mut self,
        reader: PhysicalRecordReader,
        current: RecordAnchor,
    ) -> Result<(), BlobError> {
        let selected =
            super::named_root::read_anchor(&reader, current, MAXIMUM_STAGED_RECORD_BYTES)?;
        if selected == EMPTY {
            self.empty_scratch = Some(current.record());
            return Ok(());
        }
        let mut released = Vec::new();
        let mut record = Some(current.record());
        let maximum = reader.selected_record_count();
        while let Some(next) = record {
            if released.len() as u64 >= maximum {
                return Err(BlobError::StorageUnavailable);
            }
            let frame = read_record(&reader, next, MAXIMUM_STAGED_RECORD_BYTES)?;
            released.push(next);
            if frame == EMPTY {
                break;
            }
            record = staged_parent(&frame)?;
        }
        drop(reader);
        let advance = self.scratch_advance(0, sorted_records(released))?;
        self.scratch_generation = advance.next_generation;
        let done = self.append(vec![EMPTY.to_vec()], vec![advance])?;
        let [record] = done.persisted_records() else {
            return Err(BlobError::StorageUnavailable);
        };
        self.empty_scratch = Some(*record);
        Ok(())
    }

    fn scratch_advance(
        &self,
        record_index: usize,
        released: Arc<[PersistedRecordIdentity]>,
    ) -> Result<AnchoredRecordAdvance, BlobError> {
        Ok(AnchoredRecordAdvance {
            anchor: named_scratch_anchor(),
            expected_generation: self.scratch_generation,
            next_generation: self
                .scratch_generation
                .checked_add(1)
                .ok_or(BlobError::StorageUnavailable)?,
            record_index,
            released,
        })
    }

    fn append(
        &self,
        records: Vec<Vec<u8>>,
        advances: Vec<AnchoredRecordAdvance>,
    ) -> Result<CompletedPhysicalMutation, BlobError> {
        let idempotency = material(self.runtime, self.attempt, &records, &advances);
        if advances.iter().any(|advance| !advance.released.is_empty()) {
            self.establish_release_basis(idempotency)?;
        }
        let append = AnchoredRecordAppend {
            records,
            advances,
            idempotency,
            placement: self.placement,
            deadline: self.deadline,
        };
        let batch = append
            .into_durable_append()
            .map_err(|_| BlobError::StorageUnavailable)?;
        let outcome = match batch
            .prepare_with_interruption(&self.runtime.record_submission(), None)
            .map_err(|_| BlobError::StorageUnavailable)?
        {
            PreparedDurableRecordAppend::Prepared(prepared) => prepared.execute(),
            PreparedDurableRecordAppend::Terminal(fact) => fact.outcome(),
        };
        match outcome {
            PhysicalMutationOutcome::Completed(done) => {
                self.runtime
                    .release_blob_ingest_clean_frames(done.completed_data_frame_coordinates());
                Ok(done)
            }
            PhysicalMutationOutcome::Indeterminate(_) => {
                self.runtime
                    .named_blob_unresolved()
                    .store(true, Ordering::Release);
                Err(BlobError::StorageUnavailable)
            }
            PhysicalMutationOutcome::ProvenNoEffect(_) => Err(BlobError::StorageUnavailable),
        }
    }

    fn establish_release_basis(&self, append: [u8; 32]) -> Result<(), BlobError> {
        let checkpoints = self.runtime.checkpoints();
        if checkpoints.has_durable_checkpoint_at_current_root() {
            return Ok(());
        }
        let mut sha = Sha256::new();
        sha.update(b"worth.store.named-blobs.release-checkpoint.v1");
        sha.update(append);
        let request = PhysicalCheckpointRequest::fuzzy(
            PhysicalCheckpointIdempotencyKey::new(sha.finalize().into()),
            PhysicalCheckpointDeadline::at(self.deadline.signal_deadline()),
        );
        let TransitionOutcome::Success(handle) = checkpoints.start(request).into_raw() else {
            return Err(BlobError::StorageUnavailable);
        };
        match handle.wait() {
            PhysicalCheckpointOutcome::Completed(_) => Ok(()),
            _ => Err(BlobError::StorageUnavailable),
        }
    }
}

pub(super) fn staged_payload(bytes: &[u8]) -> Result<&[u8], BlobError> {
    if bytes.starts_with(STAGED_PREFIX) && bytes.len() >= STAGED_HEADER_BYTES {
        Ok(&bytes[STAGED_HEADER_BYTES..])
    } else {
        Err(BlobError::StorageUnavailable)
    }
}

fn staged_parent(frame: &[u8]) -> Result<Option<PersistedRecordIdentity>, BlobError> {
    staged_payload(frame)?;
    decode_locator(&frame[STAGED_PREFIX.len()..STAGED_HEADER_BYTES])
}

fn material(
    runtime: &ServingPhysicalRuntime,
    attempt: [u8; 16],
    records: &[Vec<u8>],
    advances: &[AnchoredRecordAdvance],
) -> [u8; 32] {
    let mut sha = Sha256::new();
    sha.update(b"worth.store.named-blobs.append.v1");
    sha.update(runtime.runtime_identity().get().to_le_bytes());
    sha.update(attempt);
    for advance in advances {
        sha.update(advance.anchor.padded_bytes());
        sha.update(advance.expected_generation.to_le_bytes());
        sha.update((advance.released.len() as u64).to_le_bytes());
        for record in advance.released.iter() {
            sha.update(encode_locator(Some(*record)));
        }
    }
    for record in records {
        sha.update((record.len() as u64).to_le_bytes());
        sha.update(record);
    }
    sha.finalize().into()
}

fn sorted_records(mut records: Vec<PersistedRecordIdentity>) -> Arc<[PersistedRecordIdentity]> {
    records.sort_unstable();
    records.dedup();
    records.into()
}

fn open_reader(runtime: &ServingPhysicalRuntime) -> Result<PhysicalRecordReader, BlobError> {
    runtime.records().map_err(|_| BlobError::StorageUnavailable)
}
