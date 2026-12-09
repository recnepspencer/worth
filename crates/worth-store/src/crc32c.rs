//! CRC32C (Castagnoli, reflected polynomial `0x82f6_3b78`) for every durable
//! frame, manifest, page slot and blob record.
//!
//! The checksum is computed eight bytes per round from eight 256-entry
//! tables ("slicing-by-8"). `TABLES[k][i]` is the register after the
//! bit-at-a-time definition consumes byte `i` followed by `k` zero bytes, so
//! one round equals eight bytes of the bit-at-a-time loop and the output is
//! bit-identical for every input.

const REVERSED_CASTAGNOLI_POLYNOMIAL: u32 = 0x82f6_3b78;

/// One bit of the reflected CRC register: the definition every table entry
/// is derived from.
const fn bit_step(crc: u32) -> u32 {
    (crc >> 1) ^ (REVERSED_CASTAGNOLI_POLYNOMIAL & 0_u32.wrapping_sub(crc & 1))
}

/// The register after the bit-at-a-time definition consumes byte `byte`
/// followed by `zero_bytes` zero bytes.
const fn register_after(byte: u32, zero_bytes: u32) -> u32 {
    let mut crc = byte;
    let mut bit = 0;
    while bit < 8 * (zero_bytes + 1) {
        crc = bit_step(crc);
        bit += 1;
    }
    crc
}

/// Every table entry straight from its definition, so construction needs
/// no index arithmetic.
const fn slicing_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0_u32; 256]; 8];
    let mut zero_bytes = 0;
    let mut unfilled_tables: &mut [[u32; 256]] = &mut tables;
    while let [table, later_tables @ ..] = unfilled_tables {
        let mut byte = 0;
        let mut unfilled: &mut [u32] = table;
        while let [entry, later @ ..] = unfilled {
            *entry = register_after(byte, zero_bytes);
            byte += 1;
            unfilled = later;
        }
        zero_bytes += 1;
        unfilled_tables = later_tables;
    }
    tables
}

static TABLES: [[u32; 256]; 8] = slicing_tables();

/// Entry `byte` of one 256-entry table. A `u8` always indexes a 256-entry
/// table, so the `0` fallback is never taken (and compiles away).
#[inline(always)]
fn lookup(table: &[u32; 256], byte: u8) -> u32 {
    table.get(usize::from(byte)).copied().unwrap_or(0)
}

/// Consumes eight bytes: the register's low word XOR the first four bytes
/// selects tables 7..4, the last four bytes select tables 3..0.
#[inline(always)]
fn word_round(crc: u32, word: &[u8; 8]) -> u32 {
    let [w0, w1, w2, w3, w4, w5, w6, w7] = *word;
    let [l0, l1, l2, l3] = (crc ^ u32::from_le_bytes([w0, w1, w2, w3])).to_le_bytes();
    let [t0, t1, t2, t3, t4, t5, t6, t7] = &TABLES;
    lookup(t7, l0)
        ^ lookup(t6, l1)
        ^ lookup(t5, l2)
        ^ lookup(t4, l3)
        ^ lookup(t3, w4)
        ^ lookup(t2, w5)
        ^ lookup(t1, w6)
        ^ lookup(t0, w7)
}

/// Consumes one byte: eight bit steps of `crc ^ byte`.
#[inline(always)]
fn byte_round(crc: u32, byte: u8) -> u32 {
    let [low, ..] = crc.to_le_bytes();
    let [t0, ..] = &TABLES;
    (crc >> 8) ^ lookup(t0, low ^ byte)
}

fn update(mut crc: u32, bytes: &[u8]) -> u32 {
    let (words, remainder) = bytes.as_chunks::<8>();
    for word in words {
        crc = word_round(crc, word);
    }
    for byte in remainder {
        crc = byte_round(crc, *byte);
    }
    crc
}

/// The CRC32C of the concatenation of `parts`.
pub(crate) fn checksum(parts: &[&[u8]]) -> u32 {
    let mut crc = !0_u32;
    for part in parts {
        crc = update(crc, part);
    }
    !crc
}

/// The CRC32C (Castagnoli) checksum of `bytes`, as every durable artifact
/// of this crate records it.
pub fn crc32c(bytes: &[u8]) -> u32 {
    checksum(&[bytes])
}
