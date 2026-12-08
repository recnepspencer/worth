use crate::{
    decode_extent_chunk, encode_extent_chunk, ExtentChunkCoordinate, ExtentFrameDenial,
    PersistedRecordIdentity, PhysicalExtentId, PhysicalGeneration, PhysicalGenerationAuthority,
    PhysicalRecordFormatDeclaration, PhysicalReferenceAuthority, PhysicalReferenceDenialKind,
    PhysicalSegmentId,
};

#[test]
fn stale_extent_generation_denies_before_extent_record_decode() {
    let generations = PhysicalGenerationAuthority::for_canonical_physical_format();
    let references = PhysicalReferenceAuthority::for_canonical_physical_format();
    let old_cell = generations
        .extent_cell(segment(7), extent(20))
        .with_extent_generation(generation(5));
    let current_cell = generations
        .extent_cell(segment(7), extent(20))
        .with_extent_generation(generation(6));

    let denial = references
        .validate_extent(references.admit_extent(old_cell), current_cell)
        .unwrap_err();

    assert_eq!(
        denial.kind(),
        PhysicalReferenceDenialKind::StaleExtentGeneration
    );
    assert_eq!(denial.counters().extent_validation_count(), 1);
    assert_eq!(denial.counters().stale_generation_rejection_count(), 1);
}

#[test]
fn durable_extent_decode_rejects_a_stale_placement_generation() {
    let generations = PhysicalGenerationAuthority::for_canonical_physical_format();
    let current_cell = generations
        .record_extent_cell(extent(20))
        .with_extent_generation(generation(6));
    let stale_cell = generations
        .record_extent_cell(extent(20))
        .with_extent_generation(generation(5));
    let record = PersistedRecordIdentity::new([9; 16], 1).unwrap();
    let stale = ExtentChunkCoordinate::new(record, stale_cell, 7, 0, 1).unwrap();
    let current = ExtentChunkCoordinate::new(record, current_cell, 7, 0, 1).unwrap();
    let bytes = encode_extent_chunk(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
        stale,
        b"payload",
    )
    .unwrap();

    let denial =
        decode_extent_chunk(&bytes, current).expect_err("C5_PREDICATE:placement-generation");

    assert_eq!(denial, ExtentFrameDenial::GenerationMismatch);
}

fn segment(value: u64) -> PhysicalSegmentId {
    PhysicalSegmentId::from_raw(value).unwrap()
}

fn extent(value: u64) -> PhysicalExtentId {
    PhysicalExtentId::from_raw(value).unwrap()
}

fn generation(value: u64) -> PhysicalGeneration {
    PhysicalGeneration::from_raw(value).unwrap()
}
