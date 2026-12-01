use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, PersistedRecordIdentity, RecordAnchorAdvance,
    RecordAnchorTable, MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES,
};

use super::{DerivedRootUpdates, PreparedPhysicalRootProjection};

/// The anchor advances one root step makes, in ascending unique name order.
/// Fixed capacity keeps the derived root updates `Copy`.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct RecordAnchorAdvanceSet {
    entries: [Option<RecordAnchorAdvance>; MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES],
}

impl RecordAnchorAdvanceSet {
    /// `None` when `advances` exceed the per-batch bound or are not strictly
    /// ascending by name.
    pub(in crate::physical_runtime) fn new(advances: &[RecordAnchorAdvance]) -> Option<Self> {
        if advances.len() > MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES
            || advances
                .windows(2)
                .any(|pair| pair[0].name() >= pair[1].name())
        {
            return None;
        }
        let mut set = Self::default();
        for (slot, advance) in set.entries.iter_mut().zip(advances) {
            *slot = Some(*advance);
        }
        Some(set)
    }
    pub(in crate::physical_runtime) fn is_empty(&self) -> bool {
        self.entries[0].is_none()
    }
    pub(in crate::physical_runtime) fn iter(
        &self,
    ) -> impl Iterator<Item = RecordAnchorAdvance> + '_ {
        self.entries.iter().map_while(|entry| *entry)
    }
    pub(in crate::physical_runtime) fn to_vec(self) -> Vec<RecordAnchorAdvance> {
        self.iter().collect()
    }
}

impl PreparedPhysicalRootProjection {
    /// Binds this publication's anchor advances after every one was checked
    /// against the source root, before any WAL effect.
    pub(in crate::physical_runtime::record_serving) fn set_record_anchor_advances(
        &mut self,
        advances: RecordAnchorAdvanceSet,
    ) {
        self.derived_updates.record_anchor_advances = advances;
    }

    /// Stops routing the records the replaced anchored values alone reached.
    ///
    /// An inline append copies the tail page forward with every record it
    /// holds; a released record on that page stays physically present in the
    /// copied image, so it is kept as a retired witness that WAL recovery
    /// validates but the successor root does not route (as a derived-directory
    /// retirement does).
    pub(in crate::physical_runtime::record_serving) fn release_anchored_records(
        &mut self,
        released: &[PersistedRecordIdentity],
    ) {
        for record in released {
            if !self.records.contains(record)
                && let Some(placement @ CurrentPhysicalRecordPlacement::Inline(retired)) =
                    self.placements.remove(record)
                && self.placements.values().any(|current| {
                    matches!(current, CurrentPhysicalRecordPlacement::Inline(live)
                            if live.page_cell() == retired.page_cell())
                })
            {
                self.retired_inline_witnesses.insert(*record, placement);
            }
            self.drop_records.insert(*record);
        }
    }

    pub(in crate::physical_runtime) const fn recovery_record_anchor_advances(
        &self,
    ) -> RecordAnchorAdvanceSet {
        self.derived_updates.record_anchor_advances
    }
}

impl DerivedRootUpdates {
    /// The anchors the successor root selects: the current table, advanced by
    /// every request of this publication. `None` means the current root no
    /// longer matches a generation checked during planning; then no anchor
    /// of the step advances.
    pub(in crate::physical_runtime::record_serving) fn successor_record_anchors(
        &self,
        current: RecordAnchorTable,
    ) -> Option<RecordAnchorTable> {
        self.record_anchor_advances
            .iter()
            .try_fold(current, |table, advance| table.advanced(advance).ok())
    }
}
