//! Small nominal identities that never mix with each other.

use std::fmt;

use sha2::{Digest, Sha256};

macro_rules! nominal_u64 {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(u64);

        impl $name {
            pub const fn new(raw: u64) -> Self {
                Self(raw)
            }

            pub const fn get(self) -> u64 {
                self.0
            }
        }
    };
}

nominal_u64!(
    /// A branch within one home.
    BranchId
);
nominal_u64!(
    /// The disclosure partition a row belongs to; indexes and unique
    /// constraints are partitioned by it.
    ScopeKey
);

/// An interned `(schema, aspect)` pair; aspect masks are built from these.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SchemaAspectId(u32);

impl SchemaAspectId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A stable 128-bit home identity; every token a home issues binds it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HomeId([u8; 16]);

impl HomeId {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub const fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Display for HomeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// A content-addressed commit: the SHA-256 of its parents and the canonical
/// digest of its branch delta.
///
/// The same parents and delta always produce the same id, whatever thread
/// or process committed them, and no home-local sequence number enters it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CommitId([u8; 32]);

impl CommitId {
    /// Derives the id of a commit over `parents` (in parent order, first
    /// parent first) whose canonical branch delta hashes to `delta_digest`.
    pub fn derive(parents: &[CommitId], delta_digest: [u8; 32]) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"worth.commit.v1\0");
        hash.update(crate::usize_to_u64(parents.len()).to_le_bytes());
        for parent in parents {
            hash.update(parent.0);
        }
        hash.update(delta_digest);
        Self(hash.finalize().into())
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }
}

impl fmt::Display for CommitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0[..8]
            .iter()
            .try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}
