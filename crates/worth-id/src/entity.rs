//! Generational entity handles.

use std::fmt;

use crate::{derive, Domain};

/// The table an entity row lives in.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TableId(u32);

impl TableId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    /// The highest table id [`TableId::derive`] yields. Zero and the four
    /// ids above this one stay free for reserved system tables.
    pub const MAX_DERIVED: Self = Self(u32::MAX - 4);

    /// The table id a declared table `name` derives, in
    /// `1..=TableId::MAX_DERIVED`.
    pub fn derive(name: &str) -> Self {
        let [b0, b1, b2, b3, ..] = derive(Domain::Table, &[name.as_bytes()]);
        let word = u32::from_le_bytes([b0, b1, b2, b3]);
        Self(word % Self::MAX_DERIVED.0 + 1)
    }
}

/// An opaque generational handle `(table, slot, generation)`.
///
/// A slot is reused only under a higher generation, so a handle to a deleted
/// row never names its successor. The handle deliberately has no conversion
/// to or from a bare integer: consumers compare and store handles, never the
/// numbers inside them. Codecs use [`EntityId::to_le_bytes`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EntityId {
    table: TableId,
    slot: u64,
    generation: u32,
}

impl EntityId {
    /// The width of [`EntityId::to_le_bytes`].
    pub const WIRE_BYTES: usize = 16;

    pub const fn new(table: TableId, slot: u64, generation: u32) -> Self {
        Self {
            table,
            slot,
            generation,
        }
    }

    pub const fn table(self) -> TableId {
        self.table
    }

    pub const fn slot(self) -> u64 {
        self.slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }

    /// The handle for the same slot after the row it named was deleted.
    pub const fn next_generation(self) -> Option<Self> {
        match self.generation.checked_add(1) {
            Some(generation) => Some(Self { generation, ..self }),
            None => None,
        }
    }

    /// Canonical little-endian layout: table, slot, generation.
    pub fn to_le_bytes(self) -> [u8; Self::WIRE_BYTES] {
        let mut bytes = [0; Self::WIRE_BYTES];
        bytes[..4].copy_from_slice(&self.table.0.to_le_bytes());
        bytes[4..12].copy_from_slice(&self.slot.to_le_bytes());
        bytes[12..].copy_from_slice(&self.generation.to_le_bytes());
        bytes
    }

    /// Inverse of [`EntityId::to_le_bytes`]; every 16-byte string is a handle.
    pub fn from_le_bytes(bytes: [u8; Self::WIRE_BYTES]) -> Self {
        let [t0, t1, t2, t3, s0, s1, s2, s3, s4, s5, s6, s7, g0, g1, g2, g3] = bytes;
        Self {
            table: TableId(u32::from_le_bytes([t0, t1, t2, t3])),
            slot: u64::from_le_bytes([s0, s1, s2, s3, s4, s5, s6, s7]),
            generation: u32::from_le_bytes([g0, g1, g2, g3]),
        }
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}@{}", self.table.0, self.slot, self.generation)
    }
}
