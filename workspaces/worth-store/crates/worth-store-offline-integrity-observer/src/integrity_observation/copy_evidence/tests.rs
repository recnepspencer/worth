use super::*;
use crate::literal_vectors::oracle::decode_hex;
use worth_store_physical_format::integrity_declarations::wal_payloads::{
    PhysicalPageSizeClass, PhysicalRecordFormatVersion, PhysicalTierClass,
};

const STORE: [u8; 16] = [5; 16];
const OPERATION: [u8; 32] = [7; 32];
const PUBLICATION: (u64, u64) = (20, 21);

fn field(bytes: &mut Vec<u8>, value: &[u8]) {
    bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
    bytes.extend_from_slice(value);
}

// Frozen physical-format encoder output for an opaque 10-byte copy from
// arena 2 (primary) to arena 3 (cold), intent LSN 10 and publication LSN 20.
const INTENT: &str = concat!(
    "73746f72652e706879736963616c2e657874656e742d636f70792e7632010707070707070707070707070707",
    "0707070707070707070707070707070707070400000000000000030303030303030303030303030303030900",
    "0000000000000000000000000000030000000000000001000000000000000200000000000000020000000000",
    "0000000000000000000000500000000000000300000000000000000000000000000000500000000000000a00",
    "0000000000000010000000000000004000000100000009090909090909090909090909090909090909090909",
    "090909090909090909090100000000000001000000020000",
);
const PUBLICATION_BODY: &str = concat!(
    "290000000000000073746f72652e706879736963616c2e657874656e742d636f70792d7075626c6963617469",
    "6f6e2e763114000000000000002102000000000000260000000000000073746f72652e706879736963616c2e",
    "7265636f766572792d70726f6a656374696f6e2e763138040000000000000015000000000000000000010000",
    "0000000102000000000000000000000001000000000000001800000000000000030303030303030303030303",
    "03030303090000000000000001f40000000000000073746f72652e706879736963616c2e657874656e742d63",
    "6f70792e76320107070707070707070707070707070707070707070707070707070707070707070400000000",
    "0000000303030303030303030303030303030309000000000000000000000000000000030000000000000001",
    "0000000000000002000000000000000200000000000000000000000000000000500000000000000300000000",
    "000000000000000000000000500000000000000a000000000000000010000000000000004000000100000009",
    "0909090909090909090909090909090909090909090909090909090909090901000000000000010000000200",
    "000a00000000000000a1004421dcd1f9d19b904e21e2e7b39db860bb6858dbe68be35271fac2b94e25010000",
    "0000000000500000000000000002030303030303030303030303030303030900000000000000030000000000",
    "000002000000000000000a000000000000000300000000000000000000000000000000500000000000000100",
    "0000020000000000000000000000000000000000000000000000000000010000000000000000",
);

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
    let format = PhysicalRecordFormatDeclaration::builder()
        .format_version(PhysicalRecordFormatVersion::V2)
        .page_size(PhysicalPageSizeClass::KiB16)
        .admit()
        .unwrap();
    let intent_bytes = decode_hex(INTENT);
    let redo = decode_hex(PUBLICATION_BODY);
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
        (
            observed.source.0,
            observed.destination.0,
            observed.payload_bytes
        ),
        (2, 3, 10)
    );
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
