use crate::{
    BlobRecordKind, CurrentPhysicalRecordPlacement, IndexedThroughBlobPublication,
    PersistedRecordIdentity, RecordAnchorAdvance, ReleaseCustodyHeadMutationV1,
    SelectedRecordContentClass,
};
use worth_foundational::CanonicalDigestId;

use super::{
    PersistedDerivedDirectoryRetirement, PersistedReleaseCustodyHeadEffectV1,
    PersistedReleaseHeadTreeClaim, PersistedReleasedDirectoryReplacementV1,
    PersistedTerminalReleaseHeadRetirementV1,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistedDerivedDirectoryRecordBinding {
    record: PersistedBlobSemanticRecordBinding,
    indexed_through: Option<IndexedThroughBlobPublication>,
    indexed_through_quarantine: Option<Option<PersistedRecordIdentity>>,
}

impl PersistedDerivedDirectoryRecordBinding {
    pub const fn new(
        record: PersistedBlobSemanticRecordBinding,
        indexed_through: Option<IndexedThroughBlobPublication>,
    ) -> Self {
        Self {
            record,
            indexed_through,
            indexed_through_quarantine: None,
        }
    }

    pub const fn new_with_quarantine(
        record: PersistedBlobSemanticRecordBinding,
        indexed_through: Option<IndexedThroughBlobPublication>,
        indexed_through_quarantine: Option<PersistedRecordIdentity>,
    ) -> Self {
        Self {
            record,
            indexed_through,
            indexed_through_quarantine: Some(indexed_through_quarantine),
        }
    }

    pub const fn record(self) -> PersistedBlobSemanticRecordBinding {
        self.record
    }
    pub const fn indexed_through(self) -> Option<IndexedThroughBlobPublication> {
        self.indexed_through
    }
    pub const fn indexed_through_quarantine(self) -> Option<Option<PersistedRecordIdentity>> {
        self.indexed_through_quarantine
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistedBlobSemanticRecordBinding {
    record: PersistedRecordIdentity,
    record_payload_sha256: CanonicalDigestId,
    candidate_root_generation: u64,
}

/// The most anchors one record batch advances in its single root step: one
/// Home commit unit stages at most this many journal entries.
pub const MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES: usize = 8;

/// A record append that also advances one or more root-referenced record
/// anchors, each to a distinct record of the same batch, inside the batch's
/// one candidate root. The advances commit or vanish together: they are one
/// WAL member and one root step.
///
/// `released` are the records the replaced values alone reached (their
/// records and the members the new values do not carry). The candidate root
/// stops routing them, so recovery treats their older WAL images as
/// historical drops, exactly as a derived-directory retirement's dropped
/// records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedRecordAnchorAdvances {
    advances: Box<[RecordAnchorAdvance]>,
    candidate_root_generation: u64,
    released: Box<[PersistedRecordIdentity]>,
}

impl PersistedRecordAnchorAdvances {
    /// `None` for no advance, more than
    /// [`MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES`], a repeated anchor name or
    /// advanced record, generation zero, a duplicate released record, or a
    /// released record that one of the advances selects.
    pub fn new(
        mut advances: Vec<RecordAnchorAdvance>,
        candidate_root_generation: u64,
        mut released: Vec<PersistedRecordIdentity>,
    ) -> Option<Self> {
        advances.sort_unstable_by_key(|advance| advance.name());
        released.sort_unstable();
        let unique_records = (0..advances.len()).all(|i| {
            let record = advances[i].record();
            advances[i + 1..]
                .iter()
                .all(|other| other.record() != record)
                && released.binary_search(&record).is_err()
        });
        (!advances.is_empty()
            && advances.len() <= MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES
            && candidate_root_generation != 0
            && advances
                .windows(2)
                .all(|pair| pair[0].name() != pair[1].name())
            && unique_records
            && released.windows(2).all(|pair| pair[0] != pair[1]))
        .then(|| Self {
            advances: advances.into_boxed_slice(),
            candidate_root_generation,
            released: released.into_boxed_slice(),
        })
    }
    /// The advances, sorted by unique anchor name.
    pub fn advances(&self) -> &[RecordAnchorAdvance] {
        &self.advances
    }
    pub const fn candidate_root_generation(&self) -> u64 {
        self.candidate_root_generation
    }
    /// Sorted, unique records these advances stop routing.
    pub fn released(&self) -> &[PersistedRecordIdentity] {
        &self.released
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistedPhysicalRecoveryOperation {
    None,
    SessionDeclared(PersistedBlobSemanticRecordBinding),
    GenerationPublished(PersistedBlobSemanticRecordBinding),
    SessionFrontier(PersistedBlobSemanticRecordBinding),
    SessionAbandoned(PersistedBlobSemanticRecordBinding),
    RecordsDropped {
        binding: PersistedBlobSemanticRecordBinding,
        head_effect: Option<PersistedReleaseCustodyHeadEffectV1>,
        directory_replacement: Option<PersistedReleasedDirectoryReplacementV1>,
    },
    DerivedDirectory {
        binding: PersistedDerivedDirectoryRecordBinding,
        retirement: Option<PersistedDerivedDirectoryRetirement>,
    },
    ChunkReused(PersistedBlobSemanticRecordBinding),
    DedupeQuarantined(PersistedBlobSemanticRecordBinding),
    /// A terminal release head left the head tree. The only operation whose
    /// member carries no data record.
    TerminalReleaseHeadRetired(PersistedTerminalReleaseHeadRetirementV1),
    RecordAnchorsAdvanced(PersistedRecordAnchorAdvances),
}

impl PersistedBlobSemanticRecordBinding {
    pub fn new(
        record: PersistedRecordIdentity,
        record_payload_sha256: [u8; 32],
        candidate_root_generation: u64,
    ) -> Option<Self> {
        (candidate_root_generation != 0).then_some(Self {
            record,
            record_payload_sha256: CanonicalDigestId::new(record_payload_sha256),
            candidate_root_generation,
        })
    }

    pub const fn record(self) -> PersistedRecordIdentity {
        self.record
    }

    pub const fn record_payload_sha256(self) -> [u8; 32] {
        *self.record_payload_sha256.bytes()
    }

    pub const fn candidate_root_generation(self) -> u64 {
        self.candidate_root_generation
    }
}

impl PersistedPhysicalRecoveryOperation {
    /// Sorted, unique records this operation's candidate root stops routing
    /// although the source root routes them: a derived-directory retirement's
    /// replaced nodes or an anchor advance's released records. Exhaustive, so a
    /// new route-removing operation must say so here.
    pub fn retired_records(&self) -> &[PersistedRecordIdentity] {
        match self {
            Self::DerivedDirectory {
                retirement: Some(retirement),
                ..
            } => retirement.dropped_records(),
            Self::RecordAnchorsAdvanced(anchored) => anchored.released(),
            Self::None
            | Self::SessionDeclared(_)
            | Self::GenerationPublished(_)
            | Self::SessionFrontier(_)
            | Self::SessionAbandoned(_)
            | Self::RecordsDropped { .. }
            | Self::DerivedDirectory {
                retirement: None, ..
            }
            | Self::ChunkReused(_)
            | Self::DedupeQuarantined(_)
            | Self::TerminalReleaseHeadRetired(_) => &[],
        }
    }

    pub const fn is_terminal_release_head_retired(&self) -> bool {
        matches!(self, Self::TerminalReleaseHeadRetired(_))
    }

    /// The head-tree frames this operation carries, if any. Exhaustive, so a
    /// new operation must state whether it owns such a claim.
    pub const fn release_head_tree_claim(&self) -> Option<PersistedReleaseHeadTreeClaim<'_>> {
        match self {
            Self::RecordsDropped {
                head_effect: Some(effect),
                ..
            } => Some(PersistedReleaseHeadTreeClaim::Upsert(effect)),
            Self::TerminalReleaseHeadRetired(retirement) => Some(
                PersistedReleaseHeadTreeClaim::TerminalHeadRetired(retirement),
            ),
            Self::None
            | Self::SessionDeclared(_)
            | Self::GenerationPublished(_)
            | Self::SessionFrontier(_)
            | Self::SessionAbandoned(_)
            | Self::RecordsDropped {
                head_effect: None, ..
            }
            | Self::DerivedDirectory { .. }
            | Self::ChunkReused(_)
            | Self::DedupeQuarantined(_)
            | Self::RecordAnchorsAdvanced(_) => None,
        }
    }

    pub(super) fn admits(
        &self,
        source_root_generation: u64,
        records: &[PersistedRecordIdentity],
        placements: &[CurrentPhysicalRecordPlacement],
    ) -> bool {
        let binding = match self {
            Self::None => return true,
            Self::RecordAnchorsAdvanced(anchored) => {
                return anchored.advances().iter().all(|advance| {
                    records.contains(&advance.record())
                        && placements
                            .iter()
                            .any(|placement| placement.record() == advance.record())
                }) && !anchored
                    .released()
                    .iter()
                    .any(|released| records.contains(released))
                    && source_root_generation.checked_add(1)
                        == Some(anchored.candidate_root_generation());
            }
            Self::TerminalReleaseHeadRetired(retirement) => {
                return placements.is_empty()
                    && retirement.source_root_generation() == source_root_generation;
            }
            Self::DerivedDirectory {
                binding,
                retirement,
            } => {
                return admits_classified_append(
                    binding.record(),
                    source_root_generation,
                    records,
                    placements,
                ) && retirement.as_ref().is_none_or(|retirement| {
                    !retirement
                        .dropped_records()
                        .iter()
                        .any(|record| records.contains(record))
                });
            }
            Self::ChunkReused(binding) | Self::DedupeQuarantined(binding) => {
                return admits_classified_append(
                    *binding,
                    source_root_generation,
                    records,
                    placements,
                );
            }
            Self::SessionDeclared(binding)
            | Self::GenerationPublished(binding)
            | Self::SessionFrontier(binding)
            | Self::SessionAbandoned(binding) => *binding,
            Self::RecordsDropped {
                binding,
                head_effect,
                directory_replacement,
            } => {
                if head_effect.as_ref().is_some_and(|effect| {
                    !matches!(effect.mutation(), ReleaseCustodyHeadMutationV1::Upsert { next, .. }
                        if next.descriptor_record() == binding.record()
                            && next.source_root_generation() == source_root_generation)
                }) {
                    return false;
                }
                if let Some(replacement) = directory_replacement {
                    let next = replacement.next().record();
                    let [descriptor, directory] = records else {
                        return false;
                    };
                    let [CurrentPhysicalRecordPlacement::Extent(first), CurrentPhysicalRecordPlacement::Extent(second)] =
                        placements
                    else {
                        return false;
                    };
                    let a = first.arena_range();
                    let b = second.arena_range();
                    return head_effect.is_some()
                        && *descriptor == binding.record()
                        && *directory == next.record()
                        && first.record() == *descriptor
                        && second.record() == *directory
                        && first.content_class()
                            == SelectedRecordContentClass::Blob(
                                BlobRecordKind::ReclaimDescriptorV3,
                            )
                        && second.content_class() == SelectedRecordContentClass::DerivedDirectory
                        && first.extent() != second.extent()
                        && (a.arena() != b.arena()
                            || a.end() <= b.offset()
                            || b.end() <= a.offset())
                        && source_root_generation.checked_add(1)
                            == Some(binding.candidate_root_generation())
                        && next.candidate_root_generation() == binding.candidate_root_generation();
                }
                *binding
            }
        };
        records == [binding.record()]
            && matches!(
                placements,
                [CurrentPhysicalRecordPlacement::Extent(extent)]
                    if extent.record() == binding.record()
            )
            && source_root_generation.checked_add(1) == Some(binding.candidate_root_generation())
    }
}

fn admits_classified_append(
    binding: PersistedBlobSemanticRecordBinding,
    source_root_generation: u64,
    records: &[PersistedRecordIdentity],
    placements: &[CurrentPhysicalRecordPlacement],
) -> bool {
    records == [binding.record()]
        && placements
            .iter()
            .any(|placement| placement.record() == binding.record())
        && source_root_generation.checked_add(1) == Some(binding.candidate_root_generation())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DurableInlineRecordPlacement, PhysicalGeneration, PhysicalGenerationAuthority,
        PhysicalPageId, PhysicalRecordSlot, PhysicalSegmentId,
    };

    #[test]
    fn reused_chunk_claim_admits_inline_placement_and_requires_selected_target() {
        let record = PersistedRecordIdentity::new([1; 16], 2).unwrap();
        let other = PersistedRecordIdentity::new([1; 16], 3).unwrap();
        let binding = PersistedBlobSemanticRecordBinding::new(record, [4; 32], 11).unwrap();
        let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
        let segment = authority
            .segment_cell(PhysicalSegmentId::from_raw(1).unwrap())
            .with_segment_generation(PhysicalGeneration::from_raw(10).unwrap());
        let page = authority
            .page_cell(
                PhysicalSegmentId::from_raw(1).unwrap(),
                PhysicalPageId::from_raw(1).unwrap(),
            )
            .with_page_generation(PhysicalGeneration::from_raw(10).unwrap());
        let slot = authority
            .slot_cell(
                PhysicalSegmentId::from_raw(1).unwrap(),
                PhysicalPageId::from_raw(1).unwrap(),
                PhysicalRecordSlot::from_raw(1).unwrap(),
            )
            .with_slot_generation(PhysicalGeneration::from_raw(10).unwrap());
        let placement = CurrentPhysicalRecordPlacement::Inline(
            DurableInlineRecordPlacement::legacy_unknown(record, segment, page, slot, 4096, 216)
                .unwrap(),
        );
        let semantic = PersistedPhysicalRecoveryOperation::ChunkReused(binding);
        assert!(semantic.admits(10, &[record], &[placement]));
        assert!(!semantic.admits(10, &[other], &[placement]));
        assert!(!semantic.admits(9, &[record], &[placement]));
    }
}
