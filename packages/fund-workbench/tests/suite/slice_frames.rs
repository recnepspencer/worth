//! The slice frame: one encoding, and nothing but it decodes.
use fund_workbench::{decode_slice, encode_slice, MathError, VarScenarioSlice, SLICE_BYTES};

use super::books::Outcome;

/// A slice whose every field has distinct bytes, and the frame written out
/// by hand but for its digest.
const SLICE: VarScenarioSlice = VarScenarioSlice {
    horizon_days: 10,
    quantile_bucket: 339,
    path_count: 3,
    question: 0x1122_3344_5566_7788,
    min_loss_cents: -2,
    max_loss_cents: 258,
    mean_loss_cents: 86,
    total_loss_cents: 257,
    digest: 0,
};
const BODY: [&[u8]; 10] = [
    b"FWVS",
    &[1, 0],
    &[10, 0, 0, 0],
    &[0x53, 1, 0, 0],
    &[3, 0, 0, 0],
    &[0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11],
    &[0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
    &[2, 1, 0, 0, 0, 0, 0, 0],
    &[86, 0, 0, 0, 0, 0, 0, 0],
    &[1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
];

/// FNV-1a from its published parameters.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 14_695_981_039_346_656_037_u64;
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(1_099_511_628_211);
    }
    hash
}

fn sealed() -> VarScenarioSlice {
    VarScenarioSlice {
        digest: fnv1a(&BODY.concat()),
        ..SLICE
    }
}

#[test]
fn a_frame_is_its_fields_in_order_then_their_digest() -> Outcome {
    // The published FNV-1a test vector.
    assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    let mut frame = BODY.concat();
    frame.extend(sealed().digest.to_le_bytes());
    assert_eq!(frame.len(), SLICE_BYTES);
    assert_eq!(encode_slice(&sealed()), frame);
    assert_eq!(decode_slice(&frame, SLICE_BYTES)?, sealed());
    Ok(())
}

#[test]
fn a_frame_cut_anywhere_is_truncated() {
    let frame = encode_slice(&sealed());
    for found in 0..SLICE_BYTES {
        let cut: Vec<u8> = frame.iter().copied().take(found).collect();
        assert_eq!(
            decode_slice(&cut, SLICE_BYTES),
            Err(MathError::Truncated { found })
        );
    }
}

#[test]
fn bytes_after_a_frame_are_refused() {
    let mut frame = encode_slice(&sealed());
    frame.push(0);
    assert_eq!(
        decode_slice(&frame, usize::MAX),
        Err(MathError::TrailingBytes { found: 1 })
    );
}

#[test]
fn a_frame_past_the_callers_limit_is_not_read() {
    let limit = SLICE_BYTES - 1;
    assert_eq!(
        decode_slice(&[0xff; SLICE_BYTES], limit),
        Err(MathError::DecodeLimit {
            limit,
            found: SLICE_BYTES
        })
    );
}

#[test]
fn another_version_or_format_is_refused_by_name() {
    let mut newer = encode_slice(&sealed());
    if let Some(version) = newer.get_mut(4) {
        *version = 2;
    }
    assert_eq!(
        decode_slice(&newer, SLICE_BYTES),
        Err(MathError::UnsupportedVersion { found: 2 })
    );
    assert_eq!(
        decode_slice(&[0; SLICE_BYTES], SLICE_BYTES),
        Err(MathError::NotASlice)
    );
}

#[test]
fn every_flipped_bit_is_caught() {
    let frame = encode_slice(&sealed());
    for at in 0..SLICE_BYTES {
        for bit in 0..8 {
            let mut corrupt = frame.clone();
            if let Some(byte) = corrupt.get_mut(at) {
                *byte ^= 1 << bit;
            }
            assert!(
                decode_slice(&corrupt, SLICE_BYTES).is_err(),
                "bit {bit} of byte {at}"
            );
        }
    }
}
