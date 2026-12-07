//! The selected release ratchet for a post-checkpoint WAL Drop.

use super::{
    heads::SelectedReleaseHeadStep, PendingReleaseEvent,
    ReleaseCertificateCapacityDenial as Denial, SelectedReleaseBatchBasis,
    SelectedReleaseCustodyLedger, CERTIFICATE_FRAME_OVERHEAD,
};
use worth_store_physical_format::{
    BlobReclaimDescriptorV3, PersistedRecordIdentity, ReleasedDropCumulativeEvidenceV1,
    ReleasedDropTipProvenanceV1, ReleasedDropWalFateWitnessV1, MAX_CHECKPOINT_CERTIFICATE_BYTES,
    MAX_CHECKPOINT_CERTIFICATE_RECORDS, RELEASE_CHECKPOINT_ACCUMULATOR_V2_WIRE_BYTES,
    RELEASE_CHECKPOINT_BATCH_WIRE_BYTES,
};

pub(super) struct BatchEvidence {
    pub(super) descriptor: BlobReclaimDescriptorV3,
    pub(super) descriptor_record: PersistedRecordIdentity,
    pub(super) descriptor_frame_sha256: [u8; 32],
    pub(super) reservation_record: PersistedRecordIdentity,
    pub(super) reservation_frame_sha256: [u8; 32],
    pub(super) fate: ReleasedDropWalFateWitnessV1,
    pub(super) candidate_root_generation: u64,
    pub(super) candidate_root_sha256: [u8; 32],
}

pub(super) struct PreparedPendingReleaseBatch {
    event: PendingReleaseEvent,
    new_records: u16,
    new_bytes: u32,
    cumulative_dropped: u64,
    cumulative_digest: [u8; 32],
    tip: ReleasedDropTipProvenanceV1,
    terminal: bool,
}

impl SelectedReleaseCustodyLedger {
    pub(super) fn prepare_pending_batch(
        &self,
        batch: BatchEvidence,
        step: SelectedReleaseHeadStep,
    ) -> Result<PreparedPendingReleaseBatch, Denial> {
        // Terminality belongs to this descriptor's released object. Another
        // object can append a distinct batch even when the previous tip was
        // terminal; its per-object predecessor is checked in Store rejoin.
        if self.pending_drop_count() as u64 >= MAX_CHECKPOINT_CERTIFICATE_RECORDS {
            return Err(Denial::SelectedFactMismatch);
        }
        let base = batch.descriptor.base();
        let request = batch.descriptor.custody().request();
        let tip = ReleasedDropTipProvenanceV1::new(
            batch.descriptor_record,
            batch.descriptor_frame_sha256,
            batch.reservation_record,
            batch.reservation_frame_sha256,
            request,
            batch.fate,
            batch.candidate_root_generation,
            batch.candidate_root_sha256,
        )
        .map_err(|_| Denial::SelectedFactMismatch)?;
        let evidence = ReleasedDropCumulativeEvidenceV1::new(
            batch.descriptor_record,
            batch.descriptor_frame_sha256,
            batch.descriptor.custody_digest(),
            batch.reservation_record,
            batch.reservation_frame_sha256,
            batch.fate,
            batch.candidate_root_generation,
            batch.candidate_root_sha256,
            base.predecessor(),
            base.manifest_count(),
            base.terminal(),
        )
        .map_err(|_| Denial::SelectedFactMismatch)?;
        let (cumulative_dropped, cumulative_digest) = evidence
            .advance(self.cumulative_dropped, self.cumulative_digest)
            .map_err(|_| Denial::SelectedFactMismatch)?;
        let new_records = u16::try_from(self.pending_drop_count())
            .ok()
            .and_then(|count| count.checked_add(2))
            .ok_or(Denial::SelectedFactMismatch)?;
        let new_bytes = u32::try_from(
            (u64::from(new_records) - 1)
                * (RELEASE_CHECKPOINT_BATCH_WIRE_BYTES as u64 + CERTIFICATE_FRAME_OVERHEAD)
                + RELEASE_CHECKPOINT_ACCUMULATOR_V2_WIRE_BYTES as u64
                + CERTIFICATE_FRAME_OVERHEAD,
        )
        .map_err(|_| Denial::CapacityExhausted)?;
        if u64::from(new_records) > MAX_CHECKPOINT_CERTIFICATE_RECORDS
            || u64::from(new_bytes) > MAX_CHECKPOINT_CERTIFICATE_BYTES
        {
            return Err(Denial::SelectedFactMismatch);
        }
        let basis = SelectedReleaseBatchBasis {
            descriptor_record: batch.descriptor_record,
            descriptor_frame_sha256: batch.descriptor_frame_sha256,
            custody_digest: batch.descriptor.custody_digest(),
            reservation_record: batch.reservation_record,
            reservation_frame_sha256: batch.reservation_frame_sha256,
            request,
            fate: batch.fate,
            candidate_root_generation: batch.candidate_root_generation,
            candidate_root_sha256: batch.candidate_root_sha256,
            predecessor: base.predecessor(),
            cumulative_dropped,
            cumulative_digest,
            terminal: base.terminal(),
        };
        let event =
            PendingReleaseEvent::for_drop(basis, step).map_err(|_| Denial::SelectedFactMismatch)?;
        Ok(PreparedPendingReleaseBatch {
            event,
            new_records,
            new_bytes,
            cumulative_dropped,
            cumulative_digest,
            tip,
            terminal: base.terminal(),
        })
    }

    pub(super) fn install_pending_batch(&mut self, batch: PreparedPendingReleaseBatch) {
        self.pending_events.push(batch.event);
        self.used_records = batch.new_records;
        self.used_bytes = batch.new_bytes;
        self.cumulative_dropped = batch.cumulative_dropped;
        self.cumulative_digest = batch.cumulative_digest;
        self.selected_tip = Some(batch.tip);
        self.terminal = batch.terminal;
    }
}
