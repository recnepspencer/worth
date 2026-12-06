//! Members of an anchored value: content-addressed records published with the
//! value in its root decision and carried, not rewritten, by later values.

use worth_execution::ExecutionImmutableBytes;
use worth_store_physical_format::PersistedRecordIdentity;

use crate::physical_runtime::PhysicalRecordId;

/// The fixed width of one locator in an anchored record's member table.
pub const ANCHORED_RECORD_MEMBER_LOCATOR_BYTES: usize = 16 + 8 + 32 + 8;

/// The most members one anchored value may list.
pub const MAXIMUM_ANCHORED_RECORD_MEMBERS: usize = 1 << 20;

/// Where one member of an anchored value lives and what it must hash to.
///
/// A locator names a member only while the value that lists it is current:
/// reading or carrying a locator is refused once its value is replaced
/// without it. Its key is its SHA-256.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnchoredRecordMemberLocator {
    record: PhysicalRecordId,
    sha256: [u8; 32],
    length: u64,
}

impl AnchoredRecordMemberLocator {
    pub(super) const fn new(record: PhysicalRecordId, sha256: [u8; 32], length: u64) -> Self {
        Self {
            record,
            sha256,
            length,
        }
    }

    pub const fn record(&self) -> PhysicalRecordId {
        self.record
    }

    /// The member's content key: SHA-256 of its bytes.
    pub const fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    pub const fn length(&self) -> u64 {
        self.length
    }

    /// The fixed-width form an owner may keep in its own payload.
    pub fn to_bytes(&self) -> [u8; ANCHORED_RECORD_MEMBER_LOCATOR_BYTES] {
        let mut bytes = [0; ANCHORED_RECORD_MEMBER_LOCATOR_BYTES];
        bytes[..16].copy_from_slice(&self.record.allocation_epoch());
        bytes[16..24].copy_from_slice(&self.record.ordinal().to_le_bytes());
        bytes[24..56].copy_from_slice(&self.sha256);
        bytes[56..].copy_from_slice(&self.length.to_le_bytes());
        bytes
    }

    /// Decodes the fixed-width form; `None` when it names no record. A decoded
    /// locator still reads only while a current value lists it.
    pub fn from_bytes(bytes: &[u8; ANCHORED_RECORD_MEMBER_LOCATOR_BYTES]) -> Option<Self> {
        let field = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("fixed"));
        let epoch = bytes[..16].try_into().expect("fixed field");
        let record = PersistedRecordIdentity::new(epoch, field(16))?;
        Some(Self {
            record: PhysicalRecordId::from_persisted(record),
            sha256: bytes[24..56].try_into().expect("fixed field"),
            length: field(56),
        })
    }
}

/// One member of a requested anchored value, in the caller's order.
///
/// New content has two custodies with different costs. An owned member's
/// bytes move into its record batch without a copy. A shared member's bytes
/// stay with the owner that admitted them and every other observer; the
/// request holds one more handle, never a second copy, and the bytes stream
/// once into their record batch when it is prepared. Custody never changes a
/// member's content identity, kind or written bytes.
pub enum AnchoredRecordMember {
    /// Content to write. `key` must be the SHA-256 of `bytes`.
    New { key: [u8; 32], bytes: Vec<u8> },
    /// Rebuildable content placed outside inline pages shared with other records.
    NewIsolated { key: [u8; 32], bytes: Vec<u8> },
    /// Content to write from shared custody. `key` must be the SHA-256 of `bytes`.
    Shared {
        key: [u8; 32],
        bytes: ExecutionImmutableBytes,
    },
    /// Shared rebuildable content placed as `NewIsolated` is.
    SharedIsolated {
        key: [u8; 32],
        bytes: ExecutionImmutableBytes,
    },
    /// A member of the anchor's current value, kept without rewriting.
    Carried {
        locator: AnchoredRecordMemberLocator,
    },
    /// A member an `AnchoredRecordStagingSession` already made durable,
    /// adopted without rewriting. Admitted only by the publication that same
    /// session finalizes; every other publication refuses it.
    Staged {
        member: super::AnchoredRecordStagedMember,
    },
}

impl AnchoredRecordMember {
    /// The content identity a retry is compared by: key and length.
    pub(super) fn content(&self) -> ([u8; 32], u64) {
        match self {
            Self::New { key, bytes } | Self::NewIsolated { key, bytes } => {
                (*key, bytes.len() as u64)
            }
            Self::Shared { key, bytes } | Self::SharedIsolated { key, bytes } => {
                (*key, bytes.len() as u64)
            }
            Self::Carried { locator } => (locator.sha256, locator.length),
            Self::Staged { member } => (member.locator().sha256, member.locator().length),
        }
    }

    /// The record a carried or staged member keeps without writing it;
    /// `None` for a member the publication writes.
    pub(super) fn kept(&self) -> Option<AnchoredRecordMemberLocator> {
        match self {
            Self::Carried { locator } => Some(*locator),
            Self::Staged { member } => Some(member.locator()),
            Self::New { .. }
            | Self::NewIsolated { .. }
            | Self::Shared { .. }
            | Self::SharedIsolated { .. } => None,
        }
    }

    /// The content a new member writes, whatever its custody; `None` for a
    /// carried or staged member.
    pub(super) fn written(&self) -> Option<WrittenMemberContent<'_>> {
        let (key, bytes, isolated): (_, &[u8], _) = match self {
            Self::New { key, bytes } => (key, bytes, false),
            Self::NewIsolated { key, bytes } => (key, bytes, true),
            Self::Shared { key, bytes } => (key, bytes, false),
            Self::SharedIsolated { key, bytes } => (key, bytes, true),
            Self::Carried { .. } | Self::Staged { .. } => return None,
        };
        Some(WrittenMemberContent {
            key: *key,
            bytes,
            isolated,
        })
    }
}

/// The custody-independent content of one new member.
pub(super) struct WrittenMemberContent<'member> {
    pub(super) key: [u8; 32],
    pub(super) bytes: &'member [u8],
    /// Placed outside inline pages shared with other records.
    pub(super) isolated: bool,
}

impl std::fmt::Debug for AnchoredRecordMember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Carried { locator } => {
                return f.debug_struct("Carried").field("locator", locator).finish();
            }
            Self::Staged { member } => {
                return f.debug_struct("Staged").field("member", member).finish();
            }
            Self::New { .. } => "New",
            Self::NewIsolated { .. } => "NewIsolated",
            Self::Shared { .. } => "Shared",
            Self::SharedIsolated { .. } => "SharedIsolated",
        };
        let length = self.written().map_or(0, |written| written.bytes.len());
        f.debug_struct(name)
            .field("bytes", &length)
            .finish_non_exhaustive()
    }
}
