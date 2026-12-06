//! The block-at-a-time zero-run scan against the byte-at-a-time meaning it
//! replaces (`longestZeroRun` in `specs/lean/inline_page_zero_gap`), and the
//! elided run against a second read of its bytes.
use super::{elide_zero_gap, has_zero_byte, MINIMUM_ELIDED_ZERO_BYTES};

/// The leftmost longest zero run, one byte at a time.
fn byte_oracle(frame: &[u8]) -> (usize, usize) {
    let (mut best, mut run_start) = ((0, 0), 0);
    for (index, byte) in frame.iter().enumerate() {
        if *byte != 0 {
            run_start = index + 1;
        } else if index + 1 - run_start > best.1 {
            best = (run_start, index + 1 - run_start);
        }
    }
    best
}

/// What `elide_zero_gap` must return, from the oracle and a second read.
fn checked_split(frame: &[u8]) -> Option<(usize, usize)> {
    let (start, length) = byte_oracle(frame);
    (length >= MINIMUM_ELIDED_ZERO_BYTES && frame[start..start + length].iter().all(|b| *b == 0))
        .then_some((start, frame.len() - start - length))
}

fn split(frame: &[u8]) -> Option<(usize, usize)> {
    elide_zero_gap(frame).map(|gap| (gap.head.len(), gap.tail.len()))
}

/// A deterministic byte stream (xorshift), zero with probability `zeros/8`.
fn stream(seed: u64, length: usize, zeros: u64) -> Vec<u8> {
    let mut state = seed | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            if state % 8 < zeros {
                0
            } else {
                (state >> 8) as u8 | 1
            }
        })
        .collect()
}

#[test]
fn the_block_scan_elides_exactly_the_byte_scan_run_on_every_alignment() {
    // Runs and nonzero islands at every offset across block and word edges.
    for length in [0, 1, 7, 8, 15, 16, 31, 32, 33, 63, 64, 65, 97, 130] {
        for start in 0..=length {
            for run in [0, 1, 8, 15, 16, 17, 31, 32, 33, 64] {
                let mut frame = vec![0xA5_u8; length];
                let end = (start + run).min(length);
                frame[start..end].fill(0);
                assert_eq!(
                    split(&frame),
                    checked_split(&frame),
                    "{length}/{start}/{run}"
                );
                let mut island = vec![0_u8; length];
                island[start..end].fill(0x01);
                assert_eq!(
                    split(&island),
                    checked_split(&island),
                    "island {length}/{start}/{run}"
                );
            }
        }
    }
    // Sparse, dense and mixed streams, including inline-page-sized frames.
    for seed in 0..200_u64 {
        for zeros in [0, 1, 4, 7, 8] {
            let length = [40, 333, 4096, 16_384][seed as usize % 4];
            let frame = stream(seed, length, zeros);
            assert_eq!(
                split(&frame),
                checked_split(&frame),
                "seed {seed} zeros {zeros}"
            );
        }
    }
}

/// Every word over an alphabet holding zero, the borrow edges (0x01, 0x80)
/// and their neighbours: the word test is exactly "some byte is zero".
#[test]
fn the_word_zero_byte_test_is_exact_on_every_word_of_the_borrow_alphabet() {
    const ALPHABET: [u8; 5] = [0x00, 0x01, 0x7F, 0x80, 0xFF];
    for code in 0..ALPHABET.len().pow(8) {
        let bytes: [u8; 8] =
            std::array::from_fn(|at| ALPHABET[code / ALPHABET.len().pow(at as u32) % 5]);
        assert_eq!(
            has_zero_byte(u64::from_le_bytes(bytes)),
            bytes.contains(&0),
            "{bytes:02x?}"
        );
    }
}
