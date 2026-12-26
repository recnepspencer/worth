//! The name of one page, which the frame cache and the page store share.

/// One page: its slot and the generation the slot was allocated at.
///
/// A reference is plain data an upper layer may encode inside its own pages
/// (`to_bytes` / `from_bytes`). It confers nothing: every read checks it
/// against the page table, so a reference to a reclaimed and reused slot is
/// refused with [`crate::Error::StaleGeneration`] instead of reading another
/// page's bytes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PageRef {
    slot: u64,
    generation: u64,
}

impl PageRef {
    pub(crate) const fn new(slot: u64, generation: u64) -> Self {
        Self { slot, generation }
    }

    pub const fn slot(self) -> u64 {
        self.slot
    }

    pub const fn generation(self) -> u64 {
        self.generation
    }

    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&self.slot.to_le_bytes());
        bytes[8..].copy_from_slice(&self.generation.to_le_bytes());
        bytes
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        let [s0, s1, s2, s3, s4, s5, s6, s7, g0, g1, g2, g3, g4, g5, g6, g7] = bytes;
        Self {
            slot: u64::from_le_bytes([s0, s1, s2, s3, s4, s5, s6, s7]),
            generation: u64::from_le_bytes([g0, g1, g2, g3, g4, g5, g6, g7]),
        }
    }
}
