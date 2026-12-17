//! The domain abilities a policy declares, numbered densely by ascending
//! canonical identity, and the compilation of canonical sets into the
//! verified masks every decision folds.
//!
//! A grant, rule or request names abilities by [`AbilityId`]; a decision
//! folds [`Mask`] lanes. An ability the policy does not declare has no slot,
//! so it is never held: an allow of it opens nothing, a deny of it closes
//! nothing that could be open, and a request needing it is never allowed.

use crate::facts::{find, Ability, AbilityId, Rights};
use crate::kernel::{holds_slot, mask_none, mask_union, mask_with_slot, Mask, DOMAIN_SLOTS};

/// The declared domain abilities, ascending: slot `n` is the `n`th.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(crate) struct AbilityTable(Rights);

/// A request compiled against a table: the mask of what it needs, and
/// whether it needs an ability the table lacks, which no grant can hold.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Need {
    pub(crate) mask: Mask,
    pub(crate) undeclared: bool,
}

impl AbilityTable {
    /// The table with every domain ability of `abilities` declared too.
    pub(crate) fn declare(self, abilities: Rights) -> Self {
        let mut domain = abilities;
        domain.builtin = 0;
        Self(self.0.union(domain))
    }

    /// Every declared domain ability.
    pub(crate) fn rights(&self) -> Rights {
        self.0
    }

    /// The dense slot of `id`, or a slot past the table when it is not
    /// declared.
    pub(crate) fn slot(&self, id: AbilityId) -> u16 {
        match find(self.0.domain(), id) {
            Ok(at) => u16::try_from(at).unwrap_or(DOMAIN_SLOTS),
            Err(_) => DOMAIN_SLOTS,
        }
    }

    /// The mask of `rights`: every built-in ability and every declared
    /// domain one.
    pub(crate) fn mask(&self, rights: &Rights) -> Mask {
        self.need(rights).mask
    }

    /// `rights` as a request.
    pub(crate) fn need(&self, rights: &Rights) -> Need {
        let mut need = Need {
            mask: Mask {
                builtin: rights.builtin,
                ..Mask::default()
            },
            undeclared: false,
        };
        for &id in rights.domain() {
            let slot = self.slot(id);
            need.undeclared |= slot >= DOMAIN_SLOTS;
            need.mask = mask_with_slot(need.mask, slot);
        }
        need
    }

    /// Whether `mask` holds `ability`.
    pub(crate) fn holds(&self, mask: Mask, ability: Ability) -> bool {
        match ability.bit() {
            Ok(bit) => mask.builtin & bit != 0,
            Err(id) => holds_slot(mask, self.slot(id)),
        }
    }

    /// The canonical set `mask` holds.
    pub(crate) fn decode(&self, mask: Mask) -> Rights {
        let mut rights = Rights::NONE;
        rights.builtin = mask.builtin;
        for (slot, &id) in (0..DOMAIN_SLOTS).zip(self.0.domain()) {
            if holds_slot(mask, slot) {
                rights = rights.with_domain(id);
            }
        }
        rights
    }
}

impl std::fmt::Debug for AbilityTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl Mask {
    pub(crate) const fn is_empty(self) -> bool {
        mask_none(self)
    }

    #[must_use]
    pub(crate) const fn union(self, other: Self) -> Self {
        mask_union(self, other)
    }

    #[must_use]
    pub(crate) const fn intersect(self, other: Self) -> Self {
        Self {
            builtin: self.builtin & other.builtin,
            d0: self.d0 & other.d0,
            d1: self.d1 & other.d1,
            d2: self.d2 & other.d2,
            d3: self.d3 & other.d3,
        }
    }

    /// This set less every ability in `other`.
    #[must_use]
    pub(crate) const fn without(self, other: Self) -> Self {
        Self {
            builtin: self.builtin & !other.builtin,
            d0: self.d0 & !other.d0,
            d1: self.d1 & !other.d1,
            d2: self.d2 & !other.d2,
            d3: self.d3 & !other.d3,
        }
    }

    /// Whether every ability in `other` is in this set.
    pub(crate) const fn covers(self, other: Self) -> bool {
        other.without(self).is_empty()
    }
}

impl std::fmt::Debug for Mask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Mask({:#06x}, {:#x}, {:#x}, {:#x}, {:#x})",
            self.builtin, self.d0, self.d1, self.d2, self.d3
        )
    }
}
