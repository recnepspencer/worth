//! Deliberately resealed hostile v14 frames using the published table grammar.
use sha2::{Digest, Sha256};

const POSITION: std::ops::Range<usize> = 10..18;
const COMMIT: std::ops::Range<usize> = 18..26;
const DIGEST: std::ops::Range<usize> = 26..58;
const LENGTH: std::ops::Range<usize> = 58..66;
const PAYLOAD_START: usize = 66;

/// Rewrite the declared length and digest so only the intended defect
/// remains for readmission to find.
pub(crate) fn reseal_canonical_commit_frame(bytes: &mut Vec<u8>) {
    let mut logical = bytes.split_off(PAYLOAD_START);
    let mut leaves = [[0; 32]; 3];
    crate::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload(&logical)
        .frame_fields(|name, raw| {
            let index = match name {
                "position" => 0,
                "canonical" => 1,
                "original_inputs" => 2,
                _ => panic!("fixture emits only the three v8 commitment fields"),
            };
            leaves[index] = <[u8; 32]>::from(Sha256::digest(raw.0));
            Ok(())
        })
        .unwrap();
    let mut digest = Sha256::new();
    digest.update(b"worth.relational.canonical.v8\0");
    digest.update(&bytes[POSITION]);
    digest.update(&bytes[COMMIT]);
    for leaf in leaves {
        digest.update(leaf);
    }
    bytes[DIGEST].copy_from_slice(&digest.finalize());
    let tokens = table_tokens(&logical, false);
    let logical_len = logical.len() as u64;
    logical.clear();
    logical.extend_from_slice(&logical_len.to_le_bytes());
    logical.extend_from_slice(&tokens);
    let mut seal = Sha256::new_with_prefix(b"worth.relational.canonical.value-table.v14\0");
    seal.update(&bytes[POSITION]);
    seal.update(&bytes[COMMIT]);
    seal.update(&bytes[DIGEST]);
    seal.update(&logical);
    bytes.extend_from_slice(&seal.finalize());
    bytes.append(&mut logical);
    let payload_len = (bytes.len() - PAYLOAD_START) as u64;
    bytes[LENGTH].copy_from_slice(&payload_len.to_le_bytes());
}

pub(crate) fn logical_canonical_frame(frame: &[u8]) -> Vec<u8> {
    let mut logical = frame[..PAYLOAD_START].to_vec();
    logical.extend(logical_canonical_payload(frame));
    logical
}

const BULK_REFERENCE: &[u8] = &[0xc1, 0x80, 0];

fn table_tokens(input: &[u8], expand: bool) -> Vec<u8> {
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
    use crate::durability::canonical_commit_artifact::borrowed_payload::Cursor;
    let mut cursor = Cursor::for_frame(&input[*at..]);
    let (token, _) = cursor.token(false).unwrap();
    *at += token.len();
    token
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

pub(crate) fn logical_canonical_payload(frame: &[u8]) -> Vec<u8> {
    assert_eq!(&frame[..8], b"WRTHRCCA");
    assert_eq!(u16::from_le_bytes(frame[8..10].try_into().unwrap()), 15);
    let payload = table_tokens(&frame[PAYLOAD_START + 40..], true);
    assert_eq!(
        u64::from_le_bytes(
            frame[PAYLOAD_START + 32..PAYLOAD_START + 40]
                .try_into()
                .unwrap()
        ),
        payload.len() as u64
    );
    payload
}
