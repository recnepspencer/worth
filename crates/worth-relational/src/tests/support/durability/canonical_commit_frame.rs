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

/// Prepare fixture bytes from the published table grammar. A linear search
/// makes this independent of the production index used for declarations.
fn table_tokens(input: &[u8], expand: bool) -> Vec<u8> {
    use crate::durability::canonical_commit_artifact::borrowed_payload::Cursor;

    let mut cursor = Cursor::for_frame(input);
    let mut literals = Vec::<&[u8]>::new();
    let mut output = Vec::new();
    let mut pending = 1;
    while pending > 0 {
        let (token, children) = cursor.token(expand).unwrap();
        pending = pending - 1 + children;
        if expand && token[0] == 0xc1 {
            let index = token[1..]
                .iter()
                .enumerate()
                .map(|(group, byte)| usize::from(byte & 0x7f) << (group * 7))
                .sum::<usize>();
            output.extend_from_slice(literals[index]);
        } else if children == 0 && token.len() > 6 {
            if let Some(index) = literals.iter().position(|literal| *literal == token) {
                assert!(!expand);
                output.push(0xc1);
                let mut index = index;
                while index >= 128 {
                    output.push((index as u8 & 0x7f) | 0x80);
                    index >>= 7;
                }
                output.push(index as u8);
            } else {
                literals.push(token);
                output.extend_from_slice(token);
            }
        } else {
            output.extend_from_slice(token);
        }
    }
    cursor.finish().unwrap();
    output
}

pub(crate) fn logical_canonical_payload(frame: &[u8]) -> Vec<u8> {
    assert_eq!(&frame[..8], b"WRTHRCCA");
    assert_eq!(u16::from_le_bytes(frame[8..10].try_into().unwrap()), 14);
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
