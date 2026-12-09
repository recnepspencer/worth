//! What a principal may do, one ability at a time or as a set.

use std::fmt;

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
}

impl Ability {
    /// Every ability, in bit order.
    pub const ALL: [Self; 6] = [
        Self::Read,
        Self::ReadSensitive,
        Self::Reveal,
        Self::Write,
        Self::Merge,
        Self::Approve,
    ];

    const fn bit(self) -> u8 {
        1 << self as u8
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
        };
        f.write_str(name)
    }
}

/// A set of [`Ability`] values.
#[derive(Clone, Copy, Default, Eq, Hash, PartialEq)]
pub struct Rights(u8);

impl Rights {
    pub const NONE: Self = Self(0);

    /// The set holding exactly `abilities`.
    pub fn of(abilities: &[Ability]) -> Self {
        abilities
            .iter()
            .fold(Self::NONE, |rights, ability| rights.with(*ability))
    }

    #[must_use]
    pub const fn with(self, ability: Ability) -> Self {
        Self(self.0 | ability.bit())
    }

    pub const fn contains(self, ability: Ability) -> bool {
        self.0 & ability.bit() != 0
    }

    /// Whether every ability in `other` is in this set.
    pub const fn covers(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// This set less every ability in `other`.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The abilities in this set, in [`Ability::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = Ability> {
        Ability::ALL
            .into_iter()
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
