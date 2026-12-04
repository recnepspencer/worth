//! Deliberately resealed hostile frames, independently composing the current commitment.
use sha2::{Digest, Sha256};

pub(crate) fn reseal_canonical_commit_frame(bytes: &mut [u8]) {
    assert_eq!(&bytes[..8], b"WRTHRCCA");
    assert_eq!(u16::from_le_bytes(bytes[8..10].try_into().unwrap()), 14);
    assert_ne!(bytes[66], 0xc1, "hostile fixtures reseal logical payloads");
    let mut leaves = [[0; 32]; 3];
    let mut seen = 0u8;
    crate::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload(&bytes[66..])
        .frame_fields(|name, value| {
            let index = match name {
                "position" => 0,
                "canonical" => 1,
                "original_inputs" => 2,
                unexpected => panic!("unexpected canonical frame field {unexpected}"),
            };
            assert_eq!(seen & (1 << index), 0);
            seen |= 1 << index;
            leaves[index] = Sha256::digest(value.0).into();
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, 7);
    let mut digest = Sha256::new();
    digest.update(b"worth.relational.canonical.v8\0");
    digest.update(&bytes[10..26]);
    for leaf in leaves {
        digest.update(leaf);
    }
    bytes[26..58].copy_from_slice(&digest.finalize());
    let length = (bytes.len() - 66) as u64;
    bytes[58..66].copy_from_slice(&length.to_le_bytes());
}

/// The same frame re-carried as its logical payload, ready for hostile edits.
pub(crate) fn logical_canonical_frame(frame: &[u8]) -> Vec<u8> {
    let mut logical = frame[..66].to_vec();
    logical.extend(logical_canonical_payload(frame));
    reseal_canonical_commit_frame(&mut logical);
    logical
}

/// The logical payload a frame carries, expanding a coded carriage with an
/// independent reader of its published operations grammar.
pub(crate) fn logical_canonical_payload(frame: &[u8]) -> Vec<u8> {
    let stored = &frame[66..];
    if stored[0] != 0xc1 {
        return stored.to_vec();
    }
    let mut rest = &stored[33..];
    let mut logical = Vec::new();
    loop {
        let literal = leb128(&mut rest);
        logical.extend_from_slice(&rest[..literal]);
        rest = &rest[literal..];
        let copy = leb128(&mut rest);
        if copy == 0 {
            assert!(rest.is_empty());
            return logical;
        }
        let start = logical.len() - leb128(&mut rest);
        logical.extend_from_within(start..start + copy);
    }
}

fn leb128(rest: &mut &[u8]) -> usize {
    let (mut value, mut shift) = (0usize, 0);
    loop {
        let byte = rest[0];
        *rest = &rest[1..];
        value |= usize::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return value;
        }
    }
}
