//! What a principal may do, one ability at a time or as a set.

use std::fmt;

use crate::kernel::{rights_none, rights_union, READ_BIT, READ_SENSITIVE_BIT, REVEAL_BIT};
pub use crate::kernel::{AbilityId, Rights};

impl AbilityId {
    /// Distinct domain abilities one application may define. Each is one bit
    /// of a [`Rights`] set, so every set check stays a mask test.
    pub const CAPACITY: u32 = u64::BITS;

    /// The domain ability in `slot`, or `None` when `slot` is not below
    /// [`CAPACITY`](Self::CAPACITY).
    pub const fn new(slot: u32) -> Option<Self> {
        if slot < Self::CAPACITY {
            Some(Self(slot))
        } else {
            None
        }
    }

    /// The domain ability in `SLOT`, refused at compile time when `SLOT` is
    /// not below [`CAPACITY`](Self::CAPACITY).
    pub const fn slot<const SLOT: u32>() -> Self {
        const { assert!(SLOT < Self::CAPACITY, "a domain ability slot is below 64") };
        Self(SLOT)
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    const fn bit(self) -> u64 {
        1 << self.0
    }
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
    /// A domain ability the application defines. It is granted, denied,
    /// inherited and fenced exactly like a built-in data ability.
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

    /// The built-in mask bit and the domain mask bit of this ability; one of
    /// them is zero.
    const fn bits(self) -> (u16, u64) {
        match self {
            Self::Read => (1 << READ_BIT, 0),
            Self::ReadSensitive => (1 << READ_SENSITIVE_BIT, 0),
            Self::Reveal => (1 << REVEAL_BIT, 0),
            Self::Write => (1 << 3, 0),
            Self::Merge => (1 << 4, 0),
            Self::Approve => (1 << 5, 0),
            Self::Enter => (1 << 6, 0),
            Self::Commit => (1 << 7, 0),
            Self::Fork => (1 << 8, 0),
            Self::Protect => (1 << 9, 0),
            Self::BreakGlass => (1 << 10, 0),
            Self::Delete => (1 << 11, 0),
            Self::Custom(id) => (0, id.bit()),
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
            Self::Custom(id) => return write!(f, "custom-{}", id.get()),
        };
        f.write_str(name)
    }
}

impl Rights {
    pub const NONE: Self = Self {
        builtin: 0,
        custom: 0,
    };

    /// Every branch lifecycle ability: the only rights an allow on a branch
    /// opens, and none of them a right on a row.
    pub const BRANCH_LIFECYCLE: Self = Self::NONE
        .with(Ability::Enter)
        .with(Ability::Commit)
        .with(Ability::Merge)
        .with(Ability::Approve)
        .with(Ability::Fork)
        .with(Ability::Protect)
        .with(Ability::BreakGlass)
        .with(Ability::Delete);

    /// The set holding exactly `abilities`.
    pub fn of(abilities: &[Ability]) -> Self {
        abilities
            .iter()
            .fold(Self::NONE, |rights, ability| rights.with(*ability))
    }

    #[must_use]
    pub const fn with(self, ability: Ability) -> Self {
        let (builtin, custom) = ability.bits();
        self.union(Self { builtin, custom })
    }

    pub const fn contains(self, ability: Ability) -> bool {
        let (builtin, custom) = ability.bits();
        self.builtin & builtin != 0 || self.custom & custom != 0
    }

    /// Whether every ability in `other` is in this set.
    pub const fn covers(self, other: Self) -> bool {
        self.builtin & other.builtin == other.builtin && self.custom & other.custom == other.custom
    }

    pub const fn is_empty(self) -> bool {
        rights_none(self)
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        rights_union(self, other)
    }

    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        Self {
            builtin: self.builtin & other.builtin,
            custom: self.custom & other.custom,
        }
    }

    /// This set less every ability in `other`.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self {
            builtin: self.builtin & !other.builtin,
            custom: self.custom & !other.custom,
        }
    }

    /// The abilities in this set: the built-in ones in [`Ability::ALL`]
    /// order, then the domain ones by ascending slot.
    pub fn iter(self) -> impl Iterator<Item = Ability> {
        let custom = (0..AbilityId::CAPACITY)
            .filter_map(AbilityId::new)
            .map(Ability::Custom);
        Ability::ALL
            .into_iter()
            .chain(custom)
            .filter(move |ability| self.contains(*ability))
    }
}

impl fmt::Debug for Rights {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

/// The rights a read at a selected snapshot may use: those it held at the
/// snapshot that it still holds at the current head. A revocation at the head
/// therefore applies to every older pinned read at once.
pub fn effective_rights(selected: Rights, current_head: Rights) -> Rights {
    selected.intersect(current_head)
}
