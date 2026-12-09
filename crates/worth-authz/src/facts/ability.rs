//! What a principal may do, one ability at a time or as a set.

use std::fmt;

/// One consumer-defined domain ability, such as "publish" or "archive": a
/// slot below [`AbilityId::CAPACITY`] that an application names once and
/// grants like any built-in ability.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AbilityId(u32);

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

    pub const fn get(self) -> u32 {
        self.0
    }

    const fn bit(self) -> u64 {
        1 << self.0
    }
}

/// One thing a principal may do to a row or a branch.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Ability {
    /// See the row and its open fields.
    Read,
    /// See fields the schema marks sensitive.
    ReadSensitive,
    /// Open a sealed secret field. Revealing also needs [`Ability::Read`]:
    /// a reveal grant alone discloses nothing.
    Reveal,
    Write,
    /// Land a merge into a branch.
    Merge,
    /// Approve another principal's merge.
    Approve,
    /// A domain ability the application defines. It is granted, denied,
    /// inherited and fenced exactly like a built-in one.
    Custom(AbilityId),
}

impl Ability {
    /// Every built-in ability, in bit order.
    pub const ALL: [Self; 6] = [
        Self::Read,
        Self::ReadSensitive,
        Self::Reveal,
        Self::Write,
        Self::Merge,
        Self::Approve,
    ];

    /// The built-in mask bit and the domain mask bit of this ability; one of
    /// them is zero.
    const fn bits(self) -> (u8, u64) {
        match self {
            Self::Read => (1, 0),
            Self::ReadSensitive => (1 << 1, 0),
            Self::Reveal => (1 << 2, 0),
            Self::Write => (1 << 3, 0),
            Self::Merge => (1 << 4, 0),
            Self::Approve => (1 << 5, 0),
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
            Self::Custom(id) => return write!(f, "custom-{}", id.get()),
        };
        f.write_str(name)
    }
}

/// A set of [`Ability`] values: one mask for the built-in abilities and one
/// for the domain abilities. It is `Copy` and never allocates, and every set
/// operation is two mask operations.
#[derive(Clone, Copy, Default, Eq, Hash, PartialEq)]
pub struct Rights {
    builtin: u8,
    custom: u64,
}

impl Rights {
    pub const NONE: Self = Self {
        builtin: 0,
        custom: 0,
    };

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
        self.builtin == 0 && self.custom == 0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self {
            builtin: self.builtin | other.builtin,
            custom: self.custom | other.custom,
        }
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
