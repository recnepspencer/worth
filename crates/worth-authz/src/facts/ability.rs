//! What a principal may do, one ability at a time, and the canonical
//! identity of a consumer-defined one.

use std::fmt;

use super::Rights;
pub use crate::kernel::AbilityId;
use crate::kernel::{READ_BIT, READ_SENSITIVE_BIT, REVEAL_BIT};

/// The domain separator of every [`AbilityId`] digest.
const ABILITY_DOMAIN: &[u8] = b"worth.ability.v1\0";
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

impl AbilityId {
    /// The canonical identity of the domain ability `name` declared in
    /// `namespace`: a 64-bit FNV-1a digest of
    /// `"worth.ability.v1\0" || namespace || "\0" || name`. It depends on
    /// nothing but the two strings, so it is the same in every build, home,
    /// fork and backup, and declaring, reordering or removing other
    /// abilities never changes it. Program assembly refuses two declared
    /// abilities whose digests meet.
    pub const fn named(namespace: &str, name: &str) -> Self {
        let hash = fold(FNV_OFFSET, ABILITY_DOMAIN);
        let hash = fold(hash, namespace.as_bytes());
        let hash = fold(hash, b"\0");
        Self(fold(hash, name.as_bytes()))
    }

    /// The identity a stored or transmitted digest names.
    pub const fn from_digest(digest: u64) -> Self {
        Self(digest)
    }

    /// The digest grants, the wire and backups store.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for AbilityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ability#{:016x}", self.0)
    }
}

const fn fold(mut hash: u64, mut bytes: &[u8]) -> u64 {
    while let [byte, rest @ ..] = bytes {
        hash ^= u64::from_le_bytes([*byte, 0, 0, 0, 0, 0, 0, 0]);
        hash = hash.wrapping_mul(FNV_PRIME);
        bytes = rest;
    }
    hash
}

/// One thing a principal may do to a row or a branch.
///
/// Two families never mix. The *data* abilities ([`Read`](Self::Read),
/// [`ReadSensitive`](Self::ReadSensitive), [`Reveal`](Self::Reveal),
/// [`Write`](Self::Write) and every [`Custom`](Self::Custom) one) act on rows
/// and come only from grants on a row's scope, its entity, what the entity
/// inherits from, or a matching path rule. The *branch lifecycle* abilities
/// ([`Enter`](Self::Enter), [`Commit`](Self::Commit), [`Merge`](Self::Merge),
/// [`Approve`](Self::Approve), [`Fork`](Self::Fork),
/// [`Protect`](Self::Protect), [`BreakGlass`](Self::BreakGlass) and
/// [`Delete`](Self::Delete)) act on a
/// branch itself. An allow on a branch never reaches its rows: holding
/// `Read` there discloses nothing, while a deny on a branch still withholds
/// its rights from every row of the branch.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Ability {
    /// See the row and its open fields.
    Read,
    /// See fields the schema marks sensitive.
    ReadSensitive,
    /// Open a sealed secret field. Revealing also needs [`Ability::Read`]:
    /// a reveal grant alone discloses nothing.
    Reveal,
    /// Create, change or delete the row.
    Write,
    /// Land a merge into a branch.
    Merge,
    /// Approve another principal's merge.
    Approve,
    /// Open, pin, watch and read a branch. It discloses no row by itself:
    /// which rows a reader sees is decided by its data grants.
    Enter,
    /// Commit batches onto a branch; each row written also needs
    /// [`Ability::Write`] on it.
    Commit,
    /// Fork a new branch from a branch.
    Fork,
    /// Change a branch's protection.
    Protect,
    /// Activate an audited, time-bounded emergency elevation on a branch.
    BreakGlass,
    /// Delete the branch. It moves no row and opens no other branch right,
    /// and `main` is never deleted: held on `main`, it reaches only the
    /// forks that copy it.
    Delete,
    /// A domain ability the application defines, by canonical identity. It
    /// is granted, denied, inherited and fenced exactly like a built-in
    /// data ability, and held only under a policy that declares it.
    Custom(AbilityId),
}

impl Ability {
    /// Every built-in ability, in bit order. The order is persisted in every
    /// grant row, so an ability is only ever appended.
    pub const ALL: [Self; 12] = [
        Self::Read,
        Self::ReadSensitive,
        Self::Reveal,
        Self::Write,
        Self::Merge,
        Self::Approve,
        Self::Enter,
        Self::Commit,
        Self::Fork,
        Self::Protect,
        Self::BreakGlass,
        Self::Delete,
    ];

    /// Whether the ability acts on a branch itself rather than on its rows.
    pub const fn is_branch_lifecycle(self) -> bool {
        Rights::BRANCH_LIFECYCLE.contains(self)
    }

    /// The built-in mask bit of this ability, or its domain identity.
    pub(crate) const fn bit(self) -> Result<u16, AbilityId> {
        match self {
            Self::Read => Ok(1 << READ_BIT),
            Self::ReadSensitive => Ok(1 << READ_SENSITIVE_BIT),
            Self::Reveal => Ok(1 << REVEAL_BIT),
            Self::Write => Ok(1 << 3),
            Self::Merge => Ok(1 << 4),
            Self::Approve => Ok(1 << 5),
            Self::Enter => Ok(1 << 6),
            Self::Commit => Ok(1 << 7),
            Self::Fork => Ok(1 << 8),
            Self::Protect => Ok(1 << 9),
            Self::BreakGlass => Ok(1 << 10),
            Self::Delete => Ok(1 << 11),
            Self::Custom(id) => Err(id),
        }
    }
}

impl fmt::Display for Ability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Read => "read",
            Self::ReadSensitive => "read-sensitive",
            Self::Reveal => "reveal",
            Self::Write => "write",
            Self::Merge => "merge",
            Self::Approve => "approve",
            Self::Enter => "enter",
            Self::Commit => "commit",
            Self::Fork => "fork",
            Self::Protect => "protect",
            Self::BreakGlass => "break-glass",
            Self::Delete => "delete",
            Self::Custom(id) => return id.fmt(f),
        };
        f.write_str(name)
    }
}
