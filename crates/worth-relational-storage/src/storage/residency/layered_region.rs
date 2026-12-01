//! Layered regions (Store M4.8b): a local edit of a cold region prepared
//! under sparse custody publishes as a new cold region whose touched head
//! pages, summary, history member and chunk are encoded in memory over the
//! base's durable members. Its source serves those overlay members, its leaf
//! is complete (the roster composes to its content digest), checkpoint capture
//! writes only the overlay members and carries every other one, and the
//! overlay's bytes stay charged to the Head pool for the cell's life.
use std::sync::Arc;

use super::{
    PreparedResidentRegion, RegionCaptureBasis, RegionContentFailure, RelationalRegionRetention,
    RelationalRegionSparseLease,
};
use crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable;
use crate::storage::overlay::{PartitionMutationJournal, PartitionState};
use crate::storage::residency::working_set::WorkingSetCharge;

/// The edit a layered publication applies to its sparse base.
pub struct LayeredEdit<'a> {
    pub sparse: &'a super::SparseRegionImage,
    pub overlay: &'a PartitionState,
    pub journal: &'a PartitionMutationJournal,
    /// The predecessor root region's record directory.
    pub directory: &'a Arc<super::RegionRecordDirectory>,
    pub symbols: &'a RuntimeSymbolTable,
}

/// The overlay members a layered source holds and the charge funding them.
pub trait OverlayCustody: Send + Sync + std::fmt::Debug {
    fn overlay_bytes(&self) -> u64;
    fn hold(&self, charge: WorkingSetCharge);
}

/// A published layered region: its cold leaf (whose source serves the
/// overlay), the overlay's custody and the root region's facts.
pub struct LayeredRegion {
    pub cold: super::RelationalColdRegion,
    pub custody: Arc<dyn OverlayCustody>,
    /// The root region's directory when membership changed.
    pub directory: Option<Arc<super::RegionRecordDirectory>>,
    pub content_values_hashed: u64,
    /// The touched pages' rows before and after the edit, at local rows.
    pub edited: [PartitionState; 2],
}

impl PreparedResidentRegion {
    /// The layered publication of an edit prepared under `sparse` custody.
    pub(super) fn layered(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        basis: &RegionCaptureBasis<'_>,
        sparse: &RelationalRegionSparseLease,
        overlay: &PartitionState,
        journal: &PartitionMutationJournal,
        symbols: &RuntimeSymbolTable,
    ) -> Result<Self, RegionContentFailure> {
        let edit = LayeredEdit {
            sparse: sparse.image(),
            overlay,
            journal,
            directory: basis.directory,
            symbols,
        };
        let (cell, layered) = basis.retention.cell().publish_layered(execution, edit)?;
        let [before, after] = &layered.edited;
        let _ = cell
            .layered_symbols
            .set(super::RegionSymbolChanges::between(before, after));
        let leaf = &layered.cold;
        Ok(Self {
            partition_id: leaf.partition_id,
            retention: RelationalRegionRetention::new(cell, None),
            // Unused: the root region reports its cell's resident inventory.
            inventory: Default::default(),
            content_digest: leaf.content_digest,
            kind_commitment: leaf.kind_authority,
            directory: layered
                .directory
                .clone()
                .unwrap_or_else(|| basis.directory.clone()),
            live_counts: leaf.live_counts,
            entity_slots: leaf.entity_slots,
            relation_slots: leaf.relation_slots,
            content_values_hashed: layered.content_values_hashed,
            unavailable_records: leaf.unavailable_records,
            copied_truth_bytes: 0,
            new_payload_bytes: layered.custody.overlay_bytes(),
        })
    }
}
