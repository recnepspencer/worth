//! Small nominal identities that never mix with each other.

use std::fmt;

use crate::{Derivation, Domain};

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
/// The disclosure partition of a row, its indexes and unique constraints.
/// Named and derived keys use separate 62-bit hashes. Collisions within
/// either namespace are possible. The upper half is reserved for WORTH.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ScopeKey(u64);

impl ScopeKey {
    /// The initial partition of every draft.
    pub const DEFAULT: Self = Self(0);
    /// The partition of every row settled from the rows it was computed
    /// from, its witnesses. Neither [`named`](Self::named) nor
    /// [`derived`](Self::derived) reaches it, and no grant may target it:
    /// such a row is disclosed through its witnesses alone.
    pub const WITNESSED: Self = Self(u64::MAX);
    const DERIVED: u64 = 1 << 62;
    const MASK: u64 = Self::DERIVED - 1;

    /// A stable application partition. Panics on an empty name.
    pub fn named(name: &str) -> Self {
        assert!(!name.is_empty(), "scope name must be nonempty");
        let hash = Derivation::application("worth.scope.named.v1")
            .framed(name.as_bytes())
            .word();
        Self((hash & Self::MASK).max(1))
    }

    /// A partition for one domain key. Panics on an empty namespace.
    pub fn derived(namespace: &str, domain_bytes: &[u8]) -> Self {
        assert!(!namespace.is_empty(), "scope namespace must be nonempty");
        let hash = Derivation::application("worth.scope.derived.v1")
            .framed(namespace.as_bytes())
            .framed(domain_bytes)
            .word();
        Self(Self::DERIVED | (hash & Self::MASK))
    }

    #[doc(hidden)]
    pub const fn __from_raw_storage(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// An interned `(schema, aspect)` pair.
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
        let counted = Derivation::new(Domain::Commit).u64(crate::usize_to_u64(parents.len()));
        let hash = parents
            .iter()
            .fold(counted, |hash, parent| hash.fixed(&parent.0));
        Self(hash.fixed(&delta_digest).finish())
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

/// Ordered branch identities for review and landing.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BranchMergePair {
    pub target: BranchId,
    pub source: BranchId,
}

/// A new branch and the branch it opens from.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BranchTransition {
    pub from: BranchId,
    pub branch: BranchId,
}
