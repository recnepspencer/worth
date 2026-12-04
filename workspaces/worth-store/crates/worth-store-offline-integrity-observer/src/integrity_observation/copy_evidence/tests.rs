use super::*;
use worth_store_physical_format::*;

const STORE: [u8; 16] = [5; 16];
const OPERATION: [u8; 32] = [7; 32];
const PUBLICATION: (u64, u64) = (20, 21);

fn field(bytes: &mut Vec<u8>, value: &[u8]) {
    bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
    bytes.extend_from_slice(value);
}

fn fixture() -> (PhysicalRecordFormatDeclaration, PhysicalExtentCopyIntent) {
    let format = PhysicalRecordFormatDeclaration::builder()
        .format_version(PhysicalRecordFormatVersion::V2)
        .page_size(PhysicalPageSizeClass::KiB16)
        .admit()
        .unwrap();
    let record = PersistedRecordIdentity::new([3; 16], 9).unwrap();
    let cell = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(3).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(1).unwrap());
    let layout = ExtentArenaFrameLayout::new(format, 4096).unwrap();
    let length = layout.allocated_bytes(1).unwrap();
    let range =
        |arena| ExtentArenaRange::new(ExtentArenaId::new(arena).unwrap(), 0, length).unwrap();
    let source = DurableExtentRecordPlacement::new_selected(
        record,
        cell,
        10,
        range(2),
        SelectedRecordRouteMetadata::primary(SelectedRecordContentClass::Opaque).unwrap(),
    )
    .unwrap();
    let intent = PhysicalExtentCopyIntent::new_with_target_tier(
        format,
        OPERATION,
        4,
        source,
        range(3),
        4096,
        [9; 32],
        PhysicalTierClass::Cold,
    )
    .unwrap();
    (format, intent)
}

fn member(redo: &[u8]) -> Vec<u8> {
    let mut binding = Vec::new();
    field(&mut binding, BINDING_DOMAIN);
    field(&mut binding, &OPERATION);
    field(&mut binding, &STORE);
    field(&mut binding, &[1; 32]);
    binding.extend_from_slice(&[1; 16]);
    field(&mut binding, &[1; 32]);
    field(&mut binding, &[1; 32]);
    field(&mut binding, &STORE);
    binding.extend_from_slice(&[1; 24]);
    field(&mut binding, &[1; 32]);
    binding.extend_from_slice(&1_u32.to_le_bytes());
    binding.extend_from_slice(&1_u32.to_le_bytes());
    field(&mut binding, &[1; 32]);
    field(&mut binding, &[1; 32]);
    binding.extend_from_slice(&PUBLICATION.0.to_le_bytes());
    binding.extend_from_slice(&PUBLICATION.1.to_le_bytes());
    field(&mut binding, &sha256(redo));
    let mut payload = Vec::new();
    field(&mut payload, &binding);
    field(&mut payload, redo);
    payload
}

#[test]
fn observes_copy_publication_encoded_by_the_physical_format() {
    let (format, intent) = fixture();
    let intent_bytes = PhysicalExtentCopyRecord::Intent(intent).encode();
    let recipe = PersistedExtentCopyRecipe::new(intent, 10, sha256(&intent_bytes)).unwrap();
    let root = PersistedPhysicalRecoveryRootState::new(65_536, 1, 2, vec![], None, None).unwrap();
    let projection =
        PersistedPhysicalRecoveryProjection::from_source_copy(4, root, recipe).unwrap();
    let redo = encode_source_copy_publication(PUBLICATION.0, &projection);
    let copy = CopyFinalFact::decode(&member(&redo), STORE, PUBLICATION, format).unwrap();
    assert_eq!(
        (copy.source_root, copy.result_root, copy.publication_lsn),
        (4, 5, 20)
    );

    let Some(CopyEvidence::Intent(observed)) =
        CopyEvidence::decode(&intent_bytes, (10, 11), format)
    else {
        panic!("the real format intent must decode");
    };
    assert_eq!(copy.intent, observed);
    assert_eq!(
        observed.source_route_metadata.tier_class(),
        PhysicalTierClass::Primary
    );
    assert_eq!(
        observed.destination_route_metadata.tier_class(),
        PhysicalTierClass::Cold
    );

    let other_format = PhysicalRecordFormatDeclaration::builder()
        .format_version(PhysicalRecordFormatVersion::V2)
        .page_size(PhysicalPageSizeClass::KiB32)
        .admit()
        .unwrap();
    assert!(CopyFinalFact::decode(&member(&redo), STORE, PUBLICATION, other_format).is_none());
    assert!(
        CopyFinalFact::decode(&member(&redo[..redo.len() - 1]), STORE, PUBLICATION, format)
            .is_none()
    );
}
