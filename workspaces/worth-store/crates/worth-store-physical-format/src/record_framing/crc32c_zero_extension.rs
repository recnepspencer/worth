//! The CRC32C change of replacing, or inserting, one field in place,
//! computed without reading the bytes after it.
//!
//! A register bit step is linear over XOR, so replacing a field changes the
//! checksum by the field's byte difference carried over the checksummed bytes
//! after it as if they were zeros. Carrying a register over `n` zero bytes is
//! a linear map on 32 bits: a table of 32 columns. `ZERO_EXTENSION[k]` is the
//! table for `2^k` zero bytes, so any `u32` count applies one table per set
//! bit (`specs/lean/crc32c_field_restamp`).

use super::crc32c::{bit_step, byte_round};

/// `ZERO_EXTENSION[k][bit]`: the register `1 << bit` after `2^k` zero bytes.
static ZERO_EXTENSION: [[u32; 32]; 32] = zero_extension_operators();

const fn zero_extension_operators() -> [[u32; 32]; 32] {
    let mut operators = [[0_u32; 32]; 32];
    let mut bit = 0;
    while bit < 32 {
        let mut crc = 1_u32 << bit;
        let mut step = 0;
        while step < 8 {
            crc = bit_step(crc);
            step += 1;
        }
        operators[0][bit] = crc;
        bit += 1;
    }
    let mut operator = 1;
    while operator < 32 {
        let mut bit = 0;
        while bit < 32 {
            operators[operator][bit] =
                apply_operator(&operators[operator - 1], operators[operator - 1][bit]);
            bit += 1;
        }
        operator += 1;
    }
    operators
}

/// The linear map whose columns are `columns`, applied to `crc`: the XOR of
/// the columns of the bits set in `crc`.
const fn apply_operator(columns: &[u32; 32], crc: u32) -> u32 {
    let mut result = 0;
    let mut bit = 0;
    while bit < 32 {
        if (crc >> bit) & 1 == 1 {
            result ^= columns[bit];
        }
        bit += 1;
    }
    result
}

/// The register `crc` after `zero_bytes` zero bytes: one table per set bit
/// of the count, at most 32.
fn extend_over_zero_bytes(mut crc: u32, zero_bytes: u32) -> u32 {
    let mut remaining = zero_bytes;
    let mut operator = 0;
    while remaining != 0 {
        if remaining & 1 == 1 {
            crc = apply_operator(&ZERO_EXTENSION[operator], crc);
        }
        remaining >>= 1;
        operator += 1;
    }
    crc
}

/// The checksum change when the field `old` becomes `new` and `trailing`
/// checksummed bytes follow it: eight table byte rounds over the field's
/// difference, carried over the trailing bytes.
pub(super) fn field_replacement_delta(old: [u8; 8], new: [u8; 8], trailing: u32) -> u32 {
    let field = old
        .iter()
        .zip(new)
        .fold(0, |crc, (old, new)| byte_round(crc, old ^ new));
    extend_over_zero_bytes(field, trailing)
}

/// The checksum of `head ++ field ++ trailing bytes` from the checksum of
/// `head ++ trailing bytes`: the field's contribution after `head`, carried
/// over the `trailing` bytes. Reads `head` and `field`, never the trailing
/// bytes.
pub(super) fn checksum_with_field_inserted(
    head: &[u8],
    field: &[u8],
    trailing: u32,
    without_field: u32,
) -> u32 {
    let head_register = head.iter().fold(!0, |crc, byte| byte_round(crc, *byte));
    let field_register = field
        .iter()
        .fold(head_register, |crc, byte| byte_round(crc, *byte));
    without_field ^ extend_over_zero_bytes(field_register ^ head_register, trailing)
}

#[cfg(test)]
mod tests {
    use super::{checksum_with_field_inserted, extend_over_zero_bytes, field_replacement_delta};
    use crate::record_framing::crc32c::checksum;

    /// The definition, written independently of the production tables.
    fn bitwise_over_zero_bytes(mut crc: u32, zero_bytes: u32) -> u32 {
        for _ in 0..u64::from(zero_bytes) * 8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 & 0_u32.wrapping_sub(crc & 1));
        }
        crc
    }

    #[test]
    fn every_count_carries_a_register_as_that_many_zero_bytes_would() {
        let counts = (0..=70)
            .chain((0..17).map(|power| 1_u32 << power))
            .chain([4048, 16336, 65488, 99_999]);
        for count in counts {
            for crc in [0, 1, 0x8000_0000, 0xdead_beef, u32::MAX] {
                assert_eq!(
                    extend_over_zero_bytes(crc, count),
                    bitwise_over_zero_bytes(crc, count),
                    "register {crc:#x} over {count} zero bytes"
                );
            }
        }
    }

    #[test]
    fn replacing_a_field_changes_the_checksum_by_its_delta() {
        let head = [0x5a_u8; 36];
        let tail = (0..1013_u32).map(|index| index as u8).collect::<Vec<_>>();
        for (old, new) in [
            (0_u64, 1_u64),
            (7, 0x0123_4567_89ab_cdef),
            (u64::MAX, 0),
            (42, 42),
        ] {
            for trailing in [0, 1, 8, 1013] {
                let tail = &tail[..trailing];
                let before = checksum(&[&head, &old.to_le_bytes(), tail]);
                let after = checksum(&[&head, &new.to_le_bytes(), tail]);
                assert_eq!(
                    after,
                    before
                        ^ field_replacement_delta(
                            old.to_le_bytes(),
                            new.to_le_bytes(),
                            trailing as u32
                        ),
                    "{old:#x} -> {new:#x} before {trailing} bytes"
                );
            }
        }
    }

    #[test]
    fn inserting_a_field_derives_the_whole_checksum_from_the_checksum_without_it() {
        let tail = (0..2000_u32)
            .map(|index| (index * 7) as u8)
            .collect::<Vec<_>>();
        for head_bytes in [0, 1, 44] {
            let head = &tail[..head_bytes];
            for field in [&[][..], &[1, 2, 3, 4][..], &[0xff; 4][..]] {
                for trailing in [0, 3, 1956] {
                    let rest = &tail[..trailing];
                    assert_eq!(
                        checksum_with_field_inserted(
                            head,
                            field,
                            trailing as u32,
                            checksum(&[head, rest])
                        ),
                        checksum(&[head, field, rest])
                    );
                }
            }
        }
    }
}
