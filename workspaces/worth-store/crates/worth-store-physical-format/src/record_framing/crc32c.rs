//! CRC32C (Castagnoli, reflected polynomial `0x82f6_3b78`) for every durable
//! frame, manifest block and checkpoint record.
//!
//! The checksum is computed eight bytes per round from eight 256-entry
//! tables ("slicing-by-8"). `TABLES[k][i]` is the register after the
//! bit-at-a-time definition consumes byte `i` followed by `k` zero bytes, so
//! one round equals eight bytes of the bit-at-a-time loop and the output is
//! bit-identical for every input (`specs/lean/crc32c_slicing`).

#[cfg(feature = "certification-test-authority")]
std::thread_local! {
    static CHECKSUM_INVOCATIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Actual CRC32C calls on this thread; certification evidence, never admission authority.
#[cfg(feature = "certification-test-authority")]
pub fn certification_crc32c_invocations() -> u64 {
    CHECKSUM_INVOCATIONS.with(std::cell::Cell::get)
}

const REVERSED_CASTAGNOLI_POLYNOMIAL: u32 = 0x82f6_3b78;

/// One bit of the reflected CRC register: the definition every table entry
/// is derived from.
pub(super) const fn bit_step(crc: u32) -> u32 {
    (crc >> 1) ^ (REVERSED_CASTAGNOLI_POLYNOMIAL & 0_u32.wrapping_sub(crc & 1))
}

const fn slicing_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0_u32; 256]; 8];
    let mut index = 0;
    while index < 256 {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = bit_step(crc);
            bit += 1;
        }
        tables[0][index] = crc;
        index += 1;
    }
    let mut table = 1;
    while table < 8 {
        let mut index = 0;
        while index < 256 {
            let previous = tables[table - 1][index];
            tables[table][index] = (previous >> 8) ^ tables[0][(previous & 0xff) as usize];
            index += 1;
        }
        table += 1;
    }
    tables
}

static TABLES: [[u32; 256]; 8] = slicing_tables();

#[cfg(test)]
std::thread_local! {
    /// Executed (eight-byte rounds, single-byte rounds) on this thread.
    static ROUNDS: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

#[cfg(test)]
pub(crate) fn executed_rounds() -> (u64, u64) {
    ROUNDS.with(std::cell::Cell::get)
}

/// Consumes eight bytes: the register's low word XOR the first four bytes
/// selects tables 7..4, the last four bytes select tables 3..0.
fn word_round(crc: u32, word: &[u8; 8]) -> u32 {
    #[cfg(test)]
    ROUNDS.with(|rounds| rounds.set((rounds.get().0 + 1, rounds.get().1)));
    let low = crc ^ u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
    TABLES[7][usize::from(low as u8)]
        ^ TABLES[6][usize::from((low >> 8) as u8)]
        ^ TABLES[5][usize::from((low >> 16) as u8)]
        ^ TABLES[4][usize::from((low >> 24) as u8)]
        ^ TABLES[3][usize::from(word[4])]
        ^ TABLES[2][usize::from(word[5])]
        ^ TABLES[1][usize::from(word[6])]
        ^ TABLES[0][usize::from(word[7])]
}

/// Consumes one byte: eight bit steps of `crc ^ byte`.
pub(super) fn byte_round(crc: u32, byte: u8) -> u32 {
    #[cfg(test)]
    ROUNDS.with(|rounds| rounds.set((rounds.get().0, rounds.get().1 + 1)));
    (crc >> 8) ^ TABLES[0][usize::from((crc as u8) ^ byte)]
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

pub(crate) fn checksum(parts: &[&[u8]]) -> u32 {
    let mut stream = Crc32cStream::begin();
    for part in parts {
        stream.update(part);
    }
    stream.finish()
}

/// One CRC32C calculation fed in pieces, for bounded streaming readers. It is
/// one invocation however many pieces it consumes, and its value is the
/// `checksum` of their concatenation.
pub(crate) struct Crc32cStream {
    crc: u32,
}

impl Crc32cStream {
    pub(crate) fn begin() -> Self {
        #[cfg(feature = "certification-test-authority")]
        CHECKSUM_INVOCATIONS.with(|count| count.set(count.get().saturating_add(1)));
        Self { crc: !0_u32 }
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) {
        self.crc = update(self.crc, bytes);
    }

    pub(crate) const fn finish(self) -> u32 {
        !self.crc
    }
}

#[cfg(test)]
#[path = "crc32c_equivalence.rs"]
mod equivalence;
