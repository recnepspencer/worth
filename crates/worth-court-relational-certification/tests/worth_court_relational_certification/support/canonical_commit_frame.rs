//! Independently reseal hostile V14 logical data using the published digest grammar.
use sha2::{Digest, Sha256};

pub(crate) fn reseal(frame: &mut [u8]) {
    assert_eq!(&frame[..8], b"WRTHRCCA");
    assert_eq!(u16::from_le_bytes(frame[8..10].try_into().unwrap()), 14);
    assert_ne!(frame[66], 0xc1, "hostile fixtures reseal logical payloads");
    let mut digest = Sha256::new();
    digest.update(b"worth.relational.canonical.v8\0");
    digest.update(&frame[10..26]);
    for name in ["position", "canonical", "original_inputs"] {
        digest.update(Sha256::digest(crate::messagepack_value_spans::field(
            &frame[66..],
            name,
        )));
    }
    frame[26..58].copy_from_slice(&digest.finalize());
    let length = (frame.len() - 66) as u64;
    frame[58..66].copy_from_slice(&length.to_le_bytes());
}

pub(crate) fn is_coded(frame: &[u8]) -> bool {
    frame[66] == 0xc1
}

/// The logical payload a frame carries, expanding a coded carriage with an
/// independent reader of its published operations grammar.
pub(crate) fn logical_payload(frame: &[u8]) -> Vec<u8> {
    if !is_coded(frame) {
        return frame[66..].to_vec();
    }
    let mut rest = &frame[66 + 33..];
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

/// The same frame re-carried as its logical payload.
pub(crate) fn logical_frame(frame: &[u8]) -> Vec<u8> {
    let mut logical = frame[..66].to_vec();
    logical.extend(logical_payload(frame));
    reseal(&mut logical);
    logical
}

/// Re-carry `frame`'s header with coded `operations`, independently sealed.
pub(crate) fn coded_frame(frame: &[u8], operations: &[u8]) -> Vec<u8> {
    let mut seal = Sha256::new();
    seal.update(b"worth.relational.canonical.coded.v13\0");
    seal.update(&frame[10..58]);
    seal.update(operations);
    let mut bytes = frame[..66].to_vec();
    bytes.push(0xc1);
    bytes.extend_from_slice(&seal.finalize());
    bytes.extend_from_slice(operations);
    let length = (bytes.len() - 66) as u64;
    bytes[58..66].copy_from_slice(&length.to_le_bytes());
    bytes
}

pub(crate) fn leb128(rest: &mut &[u8]) -> usize {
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
