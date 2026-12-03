use super::*;
use crate::{
    DurableInlineRecordPlacement, PhysicalGeneration, PhysicalGenerationAuthority, PhysicalPageId,
    PhysicalRecordSlot, PhysicalSegmentId,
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
