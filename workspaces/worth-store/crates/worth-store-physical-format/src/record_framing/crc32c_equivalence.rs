//! The slicing-by-8 CRC32C equals the bit-at-a-time definition for every
//! input and part split, and consumes eight bytes per table round.
use super::{checksum, executed_rounds, TABLES};

/// The definition: eight register bit steps per byte, written independently
/// of the production tables.
fn bitwise(parts: &[&[u8]]) -> u32 {
    let mut crc = u32::MAX;
    for byte in parts.iter().flat_map(|part| part.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

fn pattern(length: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

#[test]
fn slicing_tables_are_the_bitwise_register_after_one_byte_and_k_zero_bytes() {
    for index in 0..=255_u8 {
        let mut crc = u32::from(index);
        for (table, entries) in TABLES.iter().enumerate() {
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0x82f6_3b78 & 0_u32.wrapping_sub(crc & 1));
            }
            assert_eq!(
                entries[usize::from(index)],
                crc,
                "table {table} byte {index}"
            );
        }
    }
}

/// The vectors `specs/lean/crc32c_slicing` decides on the model:
/// `castagnoli_check_value`, `split_check_value`, `empty_checksum` and
/// `table_entries`.
#[test]
fn checksum_reproduces_the_lean_model_vectors() {
    assert_eq!(checksum(&[b"123456789"]), 0xe306_9283);
    assert_eq!(checksum(&[b"1234", b"", b"56789"]), 0xe306_9283);
    assert_eq!(checksum(&[]), 0);
    assert_eq!(checksum(&[&[], &[]]), 0);
    assert_eq!(TABLES[0][1], 0xf26b_8303);
    assert_eq!(TABLES[0][0x80], 0x82f6_3b78);
}

#[test]
fn checksum_equals_the_bitwise_definition_for_every_length_and_split() {
    for length in 0..=67 {
        for seed in [1, 0x9e37_79b9_7f4a_7c15, u64::MAX] {
            let bytes = pattern(length, seed);
            let expected = bitwise(&[&bytes]);
            assert_eq!(checksum(&[&bytes]), expected, "length {length}");
            for split in 0..=length {
                let (head, tail) = bytes.split_at(split);
                assert_eq!(checksum(&[head, tail]), expected, "split {split}/{length}");
            }
        }
    }
}

#[test]
fn checksum_equals_the_bitwise_definition_on_page_frames_split_like_frame_headers() {
    for (length, seed) in [(4096, 3), (4095, 5), (8192, 7), (65_536, 11)] {
        let bytes = pattern(length, seed);
        let expected = bitwise(&[&bytes]);
        assert_eq!(checksum(&[&bytes]), expected);
        // Durable frames checksum the header before the checksum field and
        // the payload after it: two parts around a four-byte hole.
        for hole in [44, 45, 96, 100] {
            let joined: Vec<u8> = [&bytes[..hole], &bytes[hole + 4..]].concat();
            assert_eq!(
                checksum(&[&bytes[..hole], &bytes[hole + 4..]]),
                bitwise(&[&joined])
            );
        }
    }
}

#[test]
fn one_table_round_consumes_eight_bytes_and_tails_take_one_round_per_byte() {
    for (parts, words, tail) in [
        (vec![4096_usize], 512_u64, 0_u64),
        (vec![4095], 511, 7),
        (vec![44, 4048], 5 + 506, 4),
        (vec![0, 9, 0, 17], 1 + 2, 1 + 1),
        (vec![65_536], 8192, 0),
    ] {
        let buffers: Vec<Vec<u8>> = parts.iter().map(|&n| pattern(n, 13)).collect();
        let slices: Vec<&[u8]> = buffers.iter().map(Vec::as_slice).collect();
        let before = executed_rounds();
        let _ = checksum(&slices);
        let after = executed_rounds();
        let bytes: u64 = parts.iter().map(|&n| n as u64).sum();
        let rounds = (after.0 - before.0, after.1 - before.1);
        assert_eq!(rounds, (words, tail), "parts {parts:?}");
        // Every byte is consumed exactly once: by a word round or a tail round.
        assert_eq!(8 * rounds.0 + rounds.1, bytes);
        // The definition takes eight register steps per byte; the table
        // form takes at most one round per byte and one per eight in bulk.
        assert!(rounds.0 + rounds.1 <= bytes.div_ceil(8) + 7 * parts.len() as u64);
    }
}
