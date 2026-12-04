use super::super::*;
use sha2::{Digest, Sha256};

fn proposed(identity: [u8; 16]) -> ProposedStoreIdentity {
    ProposedStoreIdentity::from_nonzero_bytes(identity).expect("nonzero identity")
}

fn encoded_identity(identity: [u8; 16]) -> Vec<u8> {
    StoreNamespaceIdentityRecord::new(StoreNamespaceVersion::CURRENT, proposed(identity))
        .encode([1; 32])
        .to_vec()
}

fn resign(mut bytes: Vec<u8>) -> Vec<u8> {
    let digest = Sha256::digest(&bytes[..76]);
    bytes[76..].copy_from_slice(&digest);
    bytes
}

#[test]
fn identity_record_round_trips_exact_golden_bytes_at_identity_extremes() {
    const CASES: [([u8; 16], [u8; 108]); 2] = [
        (
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
            [
                0x57, 0x53, 0x54, 0x4e, 0x53, 0x49, 0x44, 0x00, 0x02, 0x00, 0x01, 0x00, 0x6c, 0x00,
                0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x00,
                0x20, 0x00, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
                0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
                0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x0c, 0x6a, 0xe7, 0x4c, 0x8a, 0xfd, 0xb0, 0x81,
                0x43, 0xe4, 0x6a, 0x15, 0x53, 0xef, 0xb3, 0x28, 0xf7, 0xa5, 0x40, 0xf3, 0x15, 0xb7,
                0xd5, 0xfe, 0xbe, 0x53, 0x02, 0xb5, 0x22, 0xa3, 0x0c, 0xcb,
            ],
        ),
        (
            [u8::MAX; 16],
            [
                0x57, 0x53, 0x54, 0x4e, 0x53, 0x49, 0x44, 0x00, 0x02, 0x00, 0x01, 0x00, 0x6c, 0x00,
                0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x10, 0x00, 0xff, 0xff, 0xff, 0xff,
                0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02, 0x00,
                0x20, 0x00, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
                0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
                0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0xfb, 0xfc, 0xb6, 0xa3, 0x65, 0x93, 0xb6, 0x77,
                0xe0, 0xd9, 0x03, 0xb4, 0x9c, 0xeb, 0x22, 0x94, 0x46, 0x20, 0x26, 0xfb, 0x48, 0x5f,
                0x08, 0xae, 0x03, 0xe3, 0xbd, 0x3c, 0xac, 0x9a, 0x3f, 0xc8,
            ],
        ),
    ];

    for (identity, golden) in CASES {
        let record =
            StoreNamespaceIdentityRecord::new(StoreNamespaceVersion::CURRENT, proposed(identity));
        let encoded = record.encode([1; 32]);
        assert_eq!(encoded, golden);
        assert_eq!(
            StoreNamespaceIdentityRecord::decode(&encoded),
            Ok((record, [1; 32]))
        );
    }
}

#[test]
fn identity_is_unavailable_after_every_structural_or_integrity_violation() {
    let valid = encoded_identity([7; 16]);
    let cases: Vec<(Vec<u8>, StoreNamespaceIdentityDecodeError)> = vec![
        (
            {
                let mut bytes = valid.clone();
                bytes[0] ^= 1;
                bytes
            },
            StoreNamespaceIdentityDecodeError::BadMagic,
        ),
        (
            valid[..valid.len() - 1].to_vec(),
            StoreNamespaceIdentityDecodeError::IncorrectLength,
        ),
        (
            {
                let mut bytes = valid.clone();
                bytes.push(0);
                bytes
            },
            StoreNamespaceIdentityDecodeError::TrailingBytes,
        ),
        (
            resign({
                let mut bytes = valid.clone();
                bytes[8..10].copy_from_slice(&3_u16.to_le_bytes());
                bytes
            }),
            StoreNamespaceIdentityDecodeError::UnsupportedEncodingVersion(3),
        ),
        (
            resign({
                let mut bytes = valid.clone();
                bytes[10..12].copy_from_slice(&2_u16.to_le_bytes());
                bytes
            }),
            StoreNamespaceIdentityDecodeError::UnsupportedNamespaceVersion(2),
        ),
        (
            {
                let mut bytes = valid.clone();
                bytes[12..16].copy_from_slice(&107_u32.to_le_bytes());
                bytes
            },
            StoreNamespaceIdentityDecodeError::IncorrectLength,
        ),
        (
            resign({
                let mut bytes = valid.clone();
                bytes[16..18].copy_from_slice(&0_u16.to_le_bytes());
                bytes
            }),
            StoreNamespaceIdentityDecodeError::MissingIdentityField,
        ),
        (
            resign({
                let mut bytes = valid.clone();
                bytes[16..18].copy_from_slice(&3_u16.to_le_bytes());
                bytes
            }),
            StoreNamespaceIdentityDecodeError::DuplicateIdentityField { declared_count: 3 },
        ),
        (
            resign({
                let mut bytes = valid.clone();
                bytes[18] = 1;
                bytes
            }),
            StoreNamespaceIdentityDecodeError::ReservedBytesNonzero,
        ),
        (
            resign({
                let mut bytes = valid.clone();
                bytes[20..22].copy_from_slice(&2_u16.to_le_bytes());
                bytes
            }),
            StoreNamespaceIdentityDecodeError::UnexpectedIdentityFieldTag(2),
        ),
        (
            resign({
                let mut bytes = valid.clone();
                bytes[22..24].copy_from_slice(&15_u16.to_le_bytes());
                bytes
            }),
            StoreNamespaceIdentityDecodeError::IncorrectIdentityFieldLength(15),
        ),
        (
            resign({
                let mut bytes = valid.clone();
                bytes[42] = 31;
                bytes
            }),
            StoreNamespaceIdentityDecodeError::InvalidRootIdentityField,
        ),
        (
            {
                let mut bytes = valid.clone();
                bytes[44] ^= 1;
                bytes
            },
            StoreNamespaceIdentityDecodeError::ChecksumMismatch,
        ),
        (
            {
                let mut bytes = valid.clone();
                bytes[24] ^= 1;
                bytes
            },
            StoreNamespaceIdentityDecodeError::ChecksumMismatch,
        ),
    ];

    for (bytes, expected) in cases {
        assert_eq!(StoreNamespaceIdentityRecord::decode(&bytes), Err(expected));
    }

    let mut zero_identity = valid;
    zero_identity[24..40].fill(0);
    assert_eq!(
        StoreNamespaceIdentityRecord::decode(&resign(zero_identity)),
        Err(StoreNamespaceIdentityDecodeError::ZeroIdentity)
    );
}
