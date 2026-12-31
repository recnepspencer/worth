//! Generational entity handles.

use crate::{derive, Derivation, Domain, ScopeKey};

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

    /// The highest table id [`TableId::derive`] yields: every id above it
    /// is free for the reserved band of [`crate::SystemTable`].
    pub const MAX_DERIVED: Self = Self(u32::MAX - 7);

    /// The table id a declared table `name` derives, in
    /// `1..=TableId::MAX_DERIVED`: the first digest word modulo
    /// `u32::MAX - 4`, plus one, and the three ids that leaves above the
    /// bound folded onto `1..=3`, so no declared name reaches the reserved
    /// band and no name below it ever moved.
    pub fn derive(name: &str) -> Self {
        let [b0, b1, b2, b3, ..] = derive(Domain::Table, &[name.as_bytes()]);
        Self(folded(u32::from_le_bytes([b0, b1, b2, b3])))
    }
}

/// The table id a name's first digest word derives.
const fn folded(word: u32) -> u32 {
    let id = word % (u32::MAX - 4) + 1;
    match id > TableId::MAX_DERIVED.0 {
        true => id - TableId::MAX_DERIVED.0,
        false => id,
    }
}

// The fold's edge, checked by the compiler: the last word below the band
// keeps its id, the three above it land on 1, 2 and 3, and the modulus
// wraps the words past them back to the bottom.
const _: () = {
    assert!(folded(u32::MAX - 8) == TableId::MAX_DERIVED.0);
    assert!(folded(u32::MAX - 7) == 1);
    assert!(folded(u32::MAX - 6) == 2);
    assert!(folded(u32::MAX - 5) == 3);
    assert!(folded(u32::MAX - 4) == 1);
    assert!(folded(u32::MAX) == 5);
    assert!(folded(0) == 1);
};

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

    /// The row of `table` that caller key `key` names in disclosure scope
    /// `scope`: the same handle on every branch, so rows two branches
    /// insert under one key are one row when they merge. Keys of another
    /// table or scope never share it, and no minted row's slot does. A
    /// keyed handle names its key rather than one lifetime: a row deleted
    /// and inserted again under its key comes back under this handle.
    pub fn keyed(table: TableId, scope: ScopeKey, key: &[u8]) -> Self {
        let slot = Derivation::new(Domain::KeyedEntity)
            .fixed(&table.0.to_le_bytes())
            .u64(scope.get())
            .framed(key)
            .slot();
        Self::new(table, slot, 0)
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

    /// Explicit diagnostic formatting (`table:slot@generation`) for devtools
    /// and error traces. [`EntityId`] deliberately does not implement `Display`
    /// so handles cannot be accidentally string-smuggled via `format!("{id}")`.
    pub fn diagnostic(self) -> String {
        format!("{}:{}@{}", self.table.0, self.slot, self.generation)
    }
}
