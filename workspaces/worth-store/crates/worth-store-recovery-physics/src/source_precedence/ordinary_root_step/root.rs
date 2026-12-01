//! The root fields ordinary members advance, folded member by member: each
//! member is checked against the root the previous one left, exactly as a
//! single root step is checked against its source.

use super::*;
use worth_store_physical_format::{RecordAnchorTable, SegmentGenerationCell};

#[derive(Clone, Copy)]
pub(super) struct RootFold {
    latest: Option<IndexedThroughBlobPublication>,
    directory: Option<DerivedFamilyRootDirectoryBinding>,
    quarantine: Option<PersistedRecordIdentity>,
    anchors: RecordAnchorTable,
    last_record: Option<PersistedRecordIdentity>,
    last_segment: Option<SegmentGenerationCell>,
    node_capacity: u16,
}

impl RootFold {
    pub(super) fn of(root: &worth_store_physical_format::DurablePhysicalRootManifest) -> Self {
        Self {
            latest: root.latest_blob_publication(),
            directory: root.derived_family_directory(),
            quarantine: root.latest_blob_quarantine(),
            anchors: root.record_anchors(),
            last_record: root.last_inline_record(),
            last_segment: root.last_inline_segment(),
            node_capacity: root.node_capacity(),
        }
    }

    /// Advances the fold by one member whose result root is
    /// `result_generation`. False where the member contradicts the root it
    /// extends.
    pub(super) fn apply(
        &mut self,
        projection: &PersistedPhysicalRecoveryProjection,
        result_generation: u64,
    ) -> bool {
        let state = projection.root_state();
        let dropped = projection.operation().retired_records();
        let removed = |record: PersistedRecordIdentity| dropped.binary_search(&record).is_ok();
        let mut latest = self.latest.filter(|value| !removed(value.record()));
        let mut directory = self.directory.filter(|value| {
            !removed(value.directory_record())
                && value
                    .indexed_through_blob_publication()
                    .is_none_or(|publication| !removed(publication.record()))
        });
        let mut quarantine = self.quarantine.filter(|value| !removed(*value));
        match projection.operation() {
            Semantic::GenerationPublished(binding) => {
                latest = IndexedThroughBlobPublication::new(
                    result_generation,
                    binding.record(),
                    binding.record_payload_sha256(),
                );
            }
            Semantic::DerivedDirectory {
                binding,
                retirement,
            } => {
                if retirement
                    .as_ref()
                    .is_some_and(|retirement| retirement.expected_previous() != self.directory)
                    || binding.indexed_through() != latest
                    || binding
                        .indexed_through_quarantine()
                        .is_some_and(|expected| expected != quarantine)
                {
                    return false;
                }
                directory = Some(DerivedFamilyRootDirectoryBinding::new(
                    binding.record().record(),
                    binding.indexed_through(),
                ));
            }
            Semantic::DedupeQuarantined(binding) => quarantine = Some(binding.record()),
            _ => {}
        }
        let prepared_wins = match (state.last_inline_segment(), self.last_segment) {
            (Some(prepared), Some(current)) => {
                (prepared.segment_id().get(), prepared.generation().get())
                    >= (current.segment_id().get(), current.generation().get())
            }
            (Some(_), None) => true,
            _ => false,
        };
        // A retained tail whose record this step stops routing leaves no tail,
        // exactly as the publishing root step projects it.
        let (last_record, last_segment) = if prepared_wins {
            (state.last_inline_record(), state.last_inline_segment())
        } else if self.last_record.is_some_and(removed) {
            (None, None)
        } else {
            (self.last_record, self.last_segment)
        };
        let anchors = match projection.operation() {
            Semantic::RecordAnchorsAdvanced(anchored) => {
                match self.anchors.advanced_all(anchored.advances()) {
                    Ok(anchors) => anchors,
                    Err(_) => return false,
                }
            }
            _ => self.anchors,
        };
        *self = Self {
            latest,
            directory,
            quarantine,
            anchors,
            last_record,
            last_segment,
            node_capacity: state.successor_manifest_capacity(),
        };
        true
    }

    /// Whether `result` is the root `source` reaches once every applied
    /// member advanced it: what no ordinary member changes is the source's.
    pub(super) fn matches(
        &self,
        source: ReleasedInventoryView<'_>,
        result: ReleasedInventoryView<'_>,
    ) -> bool {
        result.root.tree_identity() == source.root.tree_identity()
            && result.root.record_anchors() == self.anchors
            && result.root.release_custody_head_root() == source.root.release_custody_head_root()
            && result.root.next_release_custody_head_block()
                == source.root.next_release_custody_head_block()
            && result.root.requires_maintenance_protocol()
                == source.root.requires_maintenance_protocol()
            && result.root.node_capacity() == self.node_capacity
            && result.root.latest_blob_publication() == self.latest
            && result.root.derived_family_directory() == self.directory
            && result.root.latest_blob_quarantine() == self.quarantine
            && result.root.tier_epoch_anchor() == source.root.tier_epoch_anchor()
            && result.root.last_inline_record() == self.last_record
            && result.root.last_inline_segment() == self.last_segment
            && result.root.next_block() >= source.root.next_block()
            && result.root.next_segment_block() >= source.root.next_segment_block()
            && result.free.next_block() >= source.free.next_block()
    }

    pub(super) const fn node_capacity(&self) -> u16 {
        self.node_capacity
    }
}

#[cfg(test)]
pub(super) fn root_matches(
    source: ReleasedInventoryView<'_>,
    result: ReleasedInventoryView<'_>,
    projection: &PersistedPhysicalRecoveryProjection,
) -> bool {
    let mut fold = RootFold::of(source.root);
    fold.apply(projection, result.root.generation()) && fold.matches(source, result)
}
