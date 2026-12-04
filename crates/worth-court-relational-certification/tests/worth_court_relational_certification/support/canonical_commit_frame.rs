//! Independently compose v14 fixture frames from the published token grammar.
use sha2::{Digest, Sha256};

pub(crate) const TOKENS: usize = 66 + 40;

pub(crate) fn reseal(frame: &mut Vec<u8>) {
    assert_eq!(&frame[..8], b"WRTHRCCA");
    assert_eq!(u16::from_le_bytes(frame[8..10].try_into().unwrap()), 14);
    let logical = frame.split_off(66);
    let mut digest = Sha256::new_with_prefix(b"worth.relational.canonical.v8\0");
    digest.update(&frame[10..26]);
    for name in ["position", "canonical", "original_inputs"] {
        digest.update(Sha256::digest(crate::messagepack_value_spans::field(
            &logical, name,
        )));
    }
    frame[26..58].copy_from_slice(&digest.finalize());
    *frame = frame_tokens(frame, logical.len(), &token_stream(&logical, false));
}

pub(crate) fn is_normalized_smaller(frame: &[u8]) -> bool {
    logical_payload(frame).len() + 66 > frame.len()
}

pub(crate) fn logical_payload(frame: &[u8]) -> Vec<u8> {
    let logical = token_stream(&frame[TOKENS..], true);
    assert_eq!(
        logical.len() as u64,
        u64::from_le_bytes(frame[98..106].try_into().unwrap())
    );
    logical
}

pub(crate) fn logical_frame(frame: &[u8]) -> Vec<u8> {
    let mut logical = frame[..66].to_vec();
    logical.extend(logical_payload(frame));
    logical
}

/// Reseal the stored-token layer while leaving the logical digest untouched.
pub(crate) fn frame_tokens(frame: &[u8], logical_len: usize, tokens: &[u8]) -> Vec<u8> {
    let length = (logical_len as u64).to_le_bytes();
    let mut seal = Sha256::new_with_prefix(b"worth.relational.canonical.value-table.v14\0");
    seal.update(&frame[10..58]);
    seal.update(length);
    seal.update(tokens);
    let mut bytes = frame[..66].to_vec();
    bytes.extend_from_slice(&seal.finalize());
    bytes.extend_from_slice(&length);
    bytes.extend_from_slice(tokens);
    let length = (bytes.len() - 66) as u64;
    bytes[58..66].copy_from_slice(&length.to_le_bytes());
    bytes
}

fn token_stream(input: &[u8], expand: bool) -> Vec<u8> {
    let mut declarations = Vec::<&[u8]>::new();
    let mut indexes = std::collections::BTreeMap::new();
    let mut output = Vec::new();
    let mut at = 0;
    while at < input.len() {
        let width = match input[at] {
            0x80..=0x9f => Some(1),
            0xdc | 0xde => Some(3),
            0xdd | 0xdf => Some(5),
            _ => None,
        };
        if input[at] == 0xc1 {
            assert!(expand);
            let mut index = 0;
            at += 1;
            for group in 0..5 {
                let byte = input[at];
                at += 1;
                index |= usize::from(byte & 0x7f) << (group * 7);
                if byte < 128 {
                    break;
                }
            }
            output.extend_from_slice(declarations[index]);
            continue;
        }
        let token = if let Some(width) = width {
            let start = at;
            at += width;
            &input[start..at]
        } else {
            crate::messagepack_value_spans::value(input, &mut at)
        };
        if token.len() <= 6 {
            output.extend_from_slice(token);
            continue;
        }
        match indexes.entry(token) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(declarations.len() as u32);
                declarations.push(token);
                output.extend_from_slice(token);
            }
            std::collections::btree_map::Entry::Occupied(entry) => {
                assert!(!expand, "the declaration is unique");
                output.push(0xc1);
                let mut index = *entry.get();
                while index >= 128 {
                    output.push((index as u8 & 0x7f) | 0x80);
                    index >>= 7;
                }
                output.push(index as u8);
            }
        }
    }
    output
}
