//! A set of abilities by canonical identity: the form grants, rules, the
//! wire and backups hold.

use std::fmt;

use super::ability::{Ability, AbilityId};
use super::{Grant, GrantEffect, GrantTarget};

/// A set of [`Ability`] values: a mask of the built-in abilities and the
/// domain abilities by ascending canonical [`AbilityId`].
///
/// It is `Copy`, never allocates and is built in `const` context, so a
/// declaration names its rights with no home: `Rights::NONE.with(id)`.
/// A set holds at most [`DOMAIN_CAPACITY`](Self::DOMAIN_CAPACITY) domain
/// abilities, as many as one program declares. Decisions never search it:
/// the deciding policy compiles it into dense mask slots.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct Rights {
    pub(crate) builtin: u16,
    len: usize,
    domain: [AbilityId; Rights::DOMAIN_CAPACITY],
}

/// Every bit a built-in ability stands for.
const BUILTIN_BITS: u16 = (1 << Ability::ALL.len()) - 1;

/// How [`merge`] combines the domain abilities of two sets.
#[derive(Clone, Copy)]
enum Merge {
    Union,
    Intersect,
    Without,
}

impl Rights {
    /// The most domain abilities one set, and one program, holds.
    pub const DOMAIN_CAPACITY: usize = 256;

    pub const NONE: Self = Self {
        builtin: 0,
        len: 0,
        domain: [AbilityId(0); Self::DOMAIN_CAPACITY],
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

    /// Every branch-lifecycle/admin right no plugin may hold anywhere: derived
    /// directly from [`Self::BRANCH_LIFECYCLE`] minus [`Ability::Enter`] and
    /// [`Ability::Commit`], so adding any new lifecycle right automatically
    /// restricts plugins.
    pub const fn plugin_forbidden_rights() -> Self {
        Self::BRANCH_LIFECYCLE.without(Self::NONE.with(Ability::Enter).with(Ability::Commit))
    }

    /// The abilities that change a row, a head or a protection. An allow
    /// bound to a purpose never opens one: a purpose is why a caller reads,
    /// never why it may write.
    pub(crate) const CHANGING: Self = Self::NONE
        .with(Ability::Write)
        .with(Ability::Merge)
        .with(Ability::Approve)
        .with(Ability::Commit)
        .with(Ability::Protect)
        .with(Ability::BreakGlass)
        .with(Ability::Delete);

    /// The abilities that only disclose.
    pub const DISCLOSING: Self = Self::NONE
        .with(Ability::Read)
        .with(Ability::ReadSensitive)
        .with(Ability::Reveal)
        .with(Ability::Enter);

    /// The set holding exactly `abilities`.
    ///
    /// # Panics
    ///
    /// When `abilities` names more than
    /// [`DOMAIN_CAPACITY`](Self::DOMAIN_CAPACITY) distinct domain abilities.
    pub fn of(abilities: &[Ability]) -> Self {
        abilities
            .iter()
            .fold(Self::NONE, |rights, ability| rights.with(*ability))
    }

    /// The set with `ability` added.
    ///
    /// # Panics
    ///
    /// When the set already holds
    /// [`DOMAIN_CAPACITY`](Self::DOMAIN_CAPACITY) other domain abilities; in
    /// `const` context that is a compile error.
    #[must_use]
    pub const fn with(self, ability: Ability) -> Self {
        match ability.bit() {
            Ok(bit) => Self {
                builtin: self.builtin | bit,
                ..self
            },
            Err(id) => {
                let mut one = Self::NONE;
                let [first, ..] = &mut one.domain;
                *first = id;
                one.len = 1;
                self.union(one)
            }
        }
    }

    pub const fn contains(&self, ability: Ability) -> bool {
        match ability.bit() {
            Ok(bit) => self.builtin & bit != 0,
            Err(id) => find(self.domain(), id).is_ok(),
        }
    }

    /// Whether every ability in `other` is in this set.
    pub const fn covers(&self, other: Self) -> bool {
        self.builtin & other.builtin == other.builtin && other.without(*self).len == 0
    }

    pub const fn is_empty(&self) -> bool {
        self.builtin == 0 && self.len == 0
    }

    /// The abilities in either set.
    ///
    /// # Panics
    ///
    /// When together they hold more than
    /// [`DOMAIN_CAPACITY`](Self::DOMAIN_CAPACITY) domain abilities.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        let both = self.try_union(other);
        assert!(
            both.is_some(),
            "a set of abilities holds at most 256 domain abilities"
        );
        within(both)
    }

    /// The abilities in either set, or `None` when together they hold more
    /// than [`DOMAIN_CAPACITY`](Self::DOMAIN_CAPACITY) domain abilities, so
    /// no one set holds them all.
    #[must_use]
    pub const fn try_union(self, other: Self) -> Option<Self> {
        merge(
            self.builtin | other.builtin,
            self.domain(),
            other.domain(),
            Merge::Union,
        )
    }

    #[must_use]
    pub const fn intersect(self, other: Self) -> Self {
        let builtin = self.builtin & other.builtin;
        within(merge(
            builtin,
            self.domain(),
            other.domain(),
            Merge::Intersect,
        ))
    }

    /// This set less every ability in `other`.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        let builtin = self.builtin & !other.builtin;
        within(merge(
            builtin,
            self.domain(),
            other.domain(),
            Merge::Without,
        ))
    }

    /// The set with domain ability `id` added, appending in place when `id`
    /// follows every domain ability the set holds.
    pub(crate) fn with_domain(mut self, id: AbilityId) -> Self {
        let follows = self.domain().last().is_none_or(|last| last.0 < id.0);
        match self.domain.get_mut(self.len) {
            Some(slot) if follows => {
                *slot = id;
                self.len += 1;
                self
            }
            Some(_) | None => self.with(Ability::Custom(id)),
        }
    }

    /// The domain abilities of the set, by ascending identity.
    pub const fn domain(&self) -> &[AbilityId] {
        match self.domain.split_at_checked(self.len) {
            Some((held, _)) => held,
            None => &self.domain,
        }
    }

    /// The built-in abilities as a store holds them: bit `i` stands for
    /// `Ability::ALL[i]`.
    pub const fn builtin_bits(&self) -> u16 {
        self.builtin
    }

    /// The stored form [`from_stored`](Self::from_stored) reads back: the
    /// built-in bits and the ascending digests of the domain abilities.
    pub fn stored(&self) -> (u64, Vec<u64>) {
        let domain = self.domain().iter().map(|id| id.get()).collect();
        (u64::from(self.builtin), domain)
    }

    /// The set a store holds as [`builtin_bits`](Self::builtin_bits) and
    /// the digests of its [`domain`](Self::domain) abilities, or `None`
    /// when they are the stored form of no set: an unknown built-in bit,
    /// an unsorted or repeated domain list, or more than
    /// [`DOMAIN_CAPACITY`](Self::DOMAIN_CAPACITY) domain abilities. Nothing
    /// is skipped: dropping even one right could turn a persisted deny
    /// into permission.
    pub fn from_stored(builtin: u64, domain: impl IntoIterator<Item = u64>) -> Option<Self> {
        let builtin = u16::try_from(builtin)
            .ok()
            .filter(|bits| bits & !BUILTIN_BITS == 0)?;
        let mut rights = Self {
            builtin,
            ..Self::NONE
        };
        let mut previous = None;
        for id in domain {
            let slot = rights.domain.get_mut(rights.len)?;
            if previous.is_some_and(|below| below >= id) {
                return None;
            }
            previous = Some(id);
            *slot = AbilityId(id);
            rights.len += 1;
        }
        Some(rights)
    }

    /// The abilities in this set: the built-in ones in [`Ability::ALL`]
    /// order, then the domain ones by ascending identity.
    pub fn iter(self) -> impl Iterator<Item = Ability> {
        let builtin = Ability::ALL
            .into_iter()
            .filter(move |ability| self.contains(*ability));
        let domain = (0..self.len).filter_map(move |at| self.domain.get(at).copied());
        builtin.chain(domain.map(Ability::Custom))
    }
}

impl Default for Rights {
    fn default() -> Self {
        Self::NONE
    }
}

impl fmt::Debug for Rights {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

/// Where `id` sits in the ascending `ids`: `Ok` at its position, `Err` at
/// the position it would take.
pub(crate) const fn find(mut ids: &[AbilityId], id: AbilityId) -> Result<usize, usize> {
    let mut base = 0;
    loop {
        let mid = ids.len() / 2;
        match ids.split_at_checked(mid) {
            Some((below, [at, above @ ..])) => {
                if at.0 == id.0 {
                    return Ok(base + mid);
                } else if at.0 < id.0 {
                    base += mid + 1;
                    ids = above;
                } else {
                    ids = below;
                }
            }
            Some((_, [])) | None => return Err(base),
        }
    }
}

/// The set a merge keeps, which fits: an intersection or a difference holds
/// at most what its left side does, and a union was checked to.
const fn within(kept: Option<Rights>) -> Rights {
    match kept {
        Some(kept) => kept,
        None => unreachable!(),
    }
}

/// A set of `builtin` and the domain abilities `how` keeps of the ascending
/// `left` and `right`, or `None` when they exceed
/// [`Rights::DOMAIN_CAPACITY`], which only a union can.
const fn merge(
    builtin: u16,
    mut left: &[AbilityId],
    mut right: &[AbilityId],
    how: Merge,
) -> Option<Rights> {
    let mut merged = Rights::NONE;
    merged.builtin = builtin;
    let mut len = 0;
    let mut free: &mut [AbilityId] = &mut merged.domain;
    loop {
        let (keep, next) = match (left, right) {
            ([a, rest_left @ ..], [b, rest_right @ ..]) => {
                if a.0 < b.0 {
                    left = rest_left;
                    (!matches!(how, Merge::Intersect), *a)
                } else if b.0 < a.0 {
                    right = rest_right;
                    (matches!(how, Merge::Union), *b)
                } else {
                    left = rest_left;
                    right = rest_right;
                    (!matches!(how, Merge::Without), *a)
                }
            }
            ([a, rest_left @ ..], []) => {
                left = rest_left;
                (!matches!(how, Merge::Intersect), *a)
            }
            ([], [b, rest_right @ ..]) => {
                right = rest_right;
                (matches!(how, Merge::Union), *b)
            }
            ([], []) => break,
        };
        if keep {
            let [slot, rest @ ..] = free else {
                return None;
            };
            *slot = next;
            free = rest;
            len += 1;
        }
    }
    merged.len = len;
    Some(merged)
}

/// The rights a read at a selected snapshot may use: those it held at the
/// snapshot that it still holds at the current head. A revocation at the head
/// therefore applies to every older pinned read at once.
pub fn effective_rights(selected: Rights, current_head: Rights) -> Rights {
    selected.intersect(current_head)
}

/// Every branch-lifecycle/admin right no plugin may hold anywhere, derived
/// directly from [`Rights::BRANCH_LIFECYCLE`].
pub const fn plugin_forbidden_rights() -> Rights {
    Rights::plugin_forbidden_rights()
}

/// What each allow among `grants` may ever open on its target, in the order
/// given: at some instant, for some purpose, whatever a deny takes today. A
/// grant that opens nothing for its purpose is left out. A quarantine or a
/// least-privilege check decides on this, never on what stands at one
/// instant.
pub fn may_ever_hold<'g>(
    grants: impl IntoIterator<Item = &'g Grant>,
) -> Vec<(GrantTarget, Rights)> {
    (grants.into_iter())
        .filter(|grant| grant.effect() == GrantEffect::Allow)
        .map(|grant| {
            let opens = match grant.purpose() {
                None => grant.rights(),
                Some(_) => grant.rights().without(Rights::CHANGING),
            };
            (grant.target(), opens)
        })
        .filter(|(_, opens)| !opens.is_empty())
        .collect()
}
