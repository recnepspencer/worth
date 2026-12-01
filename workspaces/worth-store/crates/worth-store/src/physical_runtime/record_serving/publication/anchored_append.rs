//! Framed records with root anchor advances, submitted as one durable root
//! decision.
//!
//! Every Store-owned anchored door (the ordered journals, a bundle of ordered
//! journals and the anchored-record door) commits exactly this shape: one or
//! more framed records, one anchor advance per anchor naming the record it
//! selects and expecting the generation the door observed, a door-specific
//! idempotency material, and the ordinary durable append path. The whole
//! shape is one WAL member and one root step, so every anchor advances or
//! none does. The doors differ only in their frames, their admission checks
//! and how they name the answer.

use worth_store_physical_format::RecordAnchorName;

use super::batch::RecordBatchAnchorAdvance;
use super::durable_append::{DurableRecordAppend, DurableRecordAppendFailure};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationDeadline, RecordAppendBatch, RecordAppendDenial,
};

/// One anchor movement to a record of the append.
pub(in crate::physical_runtime) struct AnchoredRecordAdvance {
    pub(in crate::physical_runtime) anchor: RecordAnchorName,
    /// The anchor generation the door observed; zero when absent.
    pub(in crate::physical_runtime) expected_generation: u64,
    /// The generation the anchor reaches; above `expected_generation`.
    pub(in crate::physical_runtime) next_generation: u64,
    /// The index, in `AnchoredRecordAppend::records`, of the selected record.
    pub(in crate::physical_runtime) record_index: usize,
    /// Records the replaced value alone reached, dropped from the successor
    /// root's routes (sorted, unique). The ordered journals release nothing.
    pub(in crate::physical_runtime) released:
        std::sync::Arc<[worth_store_physical_format::PersistedRecordIdentity]>,
}

/// Framed records, in batch order (the receipt order), and their advances.
pub(in crate::physical_runtime) struct AnchoredRecordAppend {
    pub(in crate::physical_runtime) records: Vec<Vec<u8>>,
    /// Distinct anchors, each selecting a distinct record.
    pub(in crate::physical_runtime) advances: Vec<AnchoredRecordAdvance>,
    /// Door-specific, domain-separated idempotency material.
    pub(in crate::physical_runtime) idempotency: [u8; 32],
    pub(in crate::physical_runtime) placement: AdmittedRecordPlacementPolicy,
    pub(in crate::physical_runtime) deadline: PhysicalMutationDeadline,
}

impl AnchoredRecordAppend {
    /// One record advancing one anchor by one generation: the shape of the
    /// single-entry doors.
    pub(in crate::physical_runtime) fn single(
        record: Vec<u8>,
        anchor: RecordAnchorName,
        expected_generation: u64,
        released: std::sync::Arc<[worth_store_physical_format::PersistedRecordIdentity]>,
        idempotency: [u8; 32],
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Self {
        Self {
            records: vec![record],
            advances: vec![AnchoredRecordAdvance {
                anchor,
                expected_generation,
                next_generation: expected_generation.saturating_add(1),
                record_index: 0,
                released,
            }],
            idempotency,
            placement,
            deadline,
        }
    }

    pub(in crate::physical_runtime) fn into_durable_append(
        self,
    ) -> Result<DurableRecordAppend, DurableRecordAppendFailure> {
        let batch = self
            .records
            .into_iter()
            .fold(RecordAppendBatch::builder(), |builder, record| {
                builder.push_owned(record)
            })
            .build()
            .and_then(|batch| {
                self.advances.into_iter().try_fold(batch, |batch, advance| {
                    batch.with_anchor_advance(RecordBatchAnchorAdvance {
                        name: advance.anchor,
                        expected_generation: advance.expected_generation,
                        next_generation: advance.next_generation,
                        record_index: u16::try_from(advance.record_index)
                            .map_err(|_| RecordAppendDenial::InvalidRecordAnchorAdvance)?,
                        released: advance.released,
                    })
                })
            })
            .map_err(DurableRecordAppendFailure::Batch)?;
        Ok(DurableRecordAppend {
            batch,
            idempotency: self.idempotency,
            placement: self.placement,
            deadline: self.deadline,
        })
    }
}
