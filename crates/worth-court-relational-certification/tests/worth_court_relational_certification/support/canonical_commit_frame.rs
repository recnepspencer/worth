//! Independently compose v15 fixture frames from the published token grammar.
use sha2::{Digest, Sha256};

pub(crate) const TOKENS: usize = 66 + 40;

pub(crate) fn reseal(frame: &mut Vec<u8>) {
    assert_eq!(&frame[..8], b"WRTHRCCA");
    assert_eq!(u16::from_le_bytes(frame[8..10].try_into().unwrap()), 15);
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

const BULK_REFERENCE: &[u8] = &[0xc1, 0x80, 0];

fn token_stream(input: &[u8], expand: bool) -> Vec<u8> {
    let mut declarations = Vec::<&[u8]>::new();
    let mut indexes = std::collections::BTreeMap::new();
    let mut output = Vec::new();
    let mut at = 0;
    while at < input.len() {
        if input[at] == 0xc1 {
            assert!(expand);
            if input[at..].starts_with(BULK_REFERENCE) {
                at += BULK_REFERENCE.len();
                let (prefix, _) = byte_suffix(&input[at..]).unwrap();
                output.extend_from_slice(&input[at..at + prefix]);
                at += prefix;
            }
            let index = read_index(input, &mut at);
            output.extend_from_slice(declarations[index]);
            continue;
        }
        let bulk = byte_suffix(&input[at..]).filter(|&(prefix, size)| {
            let array_header = match input[at] {
                0xdc => 3,
                0xdd => 5,
                _ => return true,
            };
            input[at + array_header..at + prefix + size].is_ascii()
        });
        let (token, prefix) = match bulk {
            Some((prefix, suffix)) => {
                let start = at;
                at += prefix + suffix;
                (&input[start..at], prefix)
            }
            None => (ordinary_token(input, &mut at), 0),
        };
        if token.len() <= 6 {
            output.extend_from_slice(token);
            continue;
        }
        match indexes.entry((prefix != 0, &token[prefix..])) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(declarations.len() as u32);
                declarations.push(&token[prefix..]);
                output.extend_from_slice(token);
            }
            std::collections::btree_map::Entry::Occupied(entry) => {
                assert!(!expand, "the declaration is unique");
                if prefix != 0 {
                    output.extend_from_slice(BULK_REFERENCE);
                    output.extend_from_slice(&token[..prefix]);
                }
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

fn read_index(input: &[u8], at: &mut usize) -> usize {
    assert_eq!(input[*at], 0xc1);
    *at += 1;
    let mut index = 0;
    for group in 0..5 {
        let byte = input[*at];
        *at += 1;
        index |= usize::from(byte & 0x7f) << (group * 7);
        if byte < 128 {
            return index;
        }
    }
    panic!("invalid table index");
}

fn ordinary_token<'a>(input: &'a [u8], at: &mut usize) -> &'a [u8] {
    let width = match input[*at] {
        0x80..=0x9f => 1,
        0xdc | 0xde => 3,
        0xdd | 0xdf => 5,
        _ => return crate::messagepack_value_spans::value(input, at),
    };
    let start = *at;
    *at += width;
    &input[start..*at]
}

fn byte_suffix(input: &[u8]) -> Option<(usize, usize)> {
    let (header, length) = match input[0] {
        0xc4 | 0xd9 => (2, usize::from(input[1])),
        0xc5 | 0xda | 0xdc => (
            3,
            usize::from(u16::from_be_bytes(input[1..3].try_into().unwrap())),
        ),
        0xc6 | 0xdb | 0xdd => (
            5,
            u32::from_be_bytes(input[1..5].try_into().unwrap()) as usize,
        ),
        _ => return None,
    };
    let prefix = length % 4096;
    (length > prefix).then_some((header + prefix, length - prefix))
}
