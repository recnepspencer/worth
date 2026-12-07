use super::{checksum_parts, decode_frame, OfflineDurableManifestDenial, FRAME_HEADER_BYTES};
use worth_store_physical_format::PhysicalRecordFormatDeclaration;

#[test]
fn schema_three_is_admitted_only_for_routing_frames() {
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    assert!(decode_frame(&frame(8, 3, format), 8, format).is_ok());
    for kind in [2, 9] {
        assert_eq!(
            decode_frame(&frame(kind, 3, format), kind, format).err(),
            Some(OfflineDurableManifestDenial::FrameDeclarationMismatch),
            "a root manifest has one schema"
        );
    }
    assert_eq!(
        decode_frame(&frame(8, 4, format), 8, format).err(),
        Some(OfflineDurableManifestDenial::FrameDeclarationMismatch)
    );
    assert!(decode_frame(&frame(8, 2, format), 8, format).is_ok());
}

#[test]
fn corrupted_non_data_page_lsn_checks_seal_before_page_lsn_rule() {
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let mut corrupted = frame(2, 2, format);
    corrupted[36] = 1;
    assert_eq!(
        decode_frame(&corrupted, 2, format).err(),
        Some(OfflineDurableManifestDenial::FrameIntegrityMismatch)
    );
    let checksum = checksum_parts(&[&corrupted[..44]]);
    corrupted[44..48].copy_from_slice(&checksum.to_le_bytes());
    assert_eq!(
        decode_frame(&corrupted, 2, format).err(),
        Some(OfflineDurableManifestDenial::FrameDeclarationMismatch)
    );
}

fn frame(kind: u8, schema: u8, format: PhysicalRecordFormatDeclaration) -> Vec<u8> {
    let mut bytes = vec![0_u8; FRAME_HEADER_BYTES];
    bytes[..8].copy_from_slice(b"WRST0001");
    bytes[8] = kind;
    bytes[9] = schema;
    bytes[10..20].copy_from_slice(&format.canonical_identity_bytes());
    bytes[20..22].copy_from_slice(&(FRAME_HEADER_BYTES as u16).to_le_bytes());
    bytes[28..36].copy_from_slice(&1_u64.to_le_bytes());
    let checksum = checksum_parts(&[&bytes[..44]]);
    bytes[44..48].copy_from_slice(&checksum.to_le_bytes());
    bytes
}
