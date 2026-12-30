//! What a visible row discloses of each field, and what an accessor may
//! show of it.
//!
//! The audience may observe a field's value, or whether an optional field
//! is set, exactly when its policy lets the audience's rights read it: an
//! open field always, a sensitive one with read-sensitive, a capability
//! field with its named domain ability (never with read-sensitive alone),
//! and a secret one only with reveal. A secret field the audience may not
//! reveal is sealed: it shows its summary and nothing else, never its value
//! and never whether an optional secret is set.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use super::rights::holds;
use super::rights::{holds_builtin, holds_slot, AbilityId, Mask, READ_SENSITIVE_BIT, REVEAL_BIT};

verus_items! {
    /// What a visible row discloses of one field.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub enum FieldPolicy {
        /// Disclosed whenever the row is visible.
        Open,
        /// Disclosed only with [`Ability::ReadSensitive`](crate::Ability::ReadSensitive);
        /// otherwise withheld.
        Sensitive,
        /// Disclosed only with the named domain ability
        /// ([`Ability::Custom`](crate::Ability::Custom)) on the row; otherwise
        /// withheld. Read-sensitive alone never discloses it, so one
        /// capability's fields never leak to holders of another.
        Capability(AbilityId),
        /// A sealed secret: a visible row shows its summary, and the sealed
        /// envelope is released for revealing only with both
        /// [`Ability::Read`](crate::Ability::Read) and
        /// [`Ability::Reveal`](crate::Ability::Reveal).
        Secret,
    }

    /// One field's disclosure bits: whether it may influence what the
    /// audience observes, whether its sealed envelope is released, and
    /// whether it is shown only as its summary.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) struct FieldBits {
        pub(crate) disclosed: bool,
        pub(crate) revealable: bool,
        pub(crate) sealed: bool,
    }

    /// What one audience may observe of one field of a row: the single
    /// decision every accessor matches on.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub enum FieldAccess {
        /// Nothing: the row is hidden or the field withheld. Neither its
        /// value nor whether it is set may influence what the audience
        /// observes.
        Withheld,
        /// A secret shown only as its summary: neither its value nor whether
        /// it is set.
        Sealed,
        /// A secret whose sealed envelope the audience may open, and whether
        /// it is set.
        Revealable,
        /// The stored value, and whether it is set.
        Observed,
    }

    /// How one disclosed field is projected, or why its stored value cannot
    /// be.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum FieldView {
        Withheld,
        /// The stored value itself.
        Plain,
        /// A secret shown as its summary only.
        Redacted,
        /// A secret whose envelope the audience may open.
        Revealable,
        /// A secret field holding something other than a sealed secret.
        Unsealed,
        /// A sealed secret outside a secret field.
        Misplaced,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Whether a visible row's audience holding `rights` may observe the
    /// field's value, or whether it is set; `slot` is the dense slot of a
    /// capability field's ability in the table `rights` is numbered by.
    pub(crate) open spec fn readable(policy: FieldPolicy, rights: Mask, slot: u16) -> bool {
        match policy {
            FieldPolicy::Open => true,
            FieldPolicy::Sensitive => holds(rights, READ_SENSITIVE_BIT as int),
            FieldPolicy::Capability(_) => slot < 256 && holds(rights, slot as int + 16),
            FieldPolicy::Secret => holds(rights, REVEAL_BIT as int),
        }
    }

    /// The bits a visible row's field holds under `policy`.
    pub(crate) open spec fn bits_of(policy: FieldPolicy, rights: Mask, slot: u16) -> FieldBits {
        let secret = policy == FieldPolicy::Secret;
        let readable = readable(policy, rights, slot);
        FieldBits { disclosed: readable || secret, revealable: secret && readable, sealed: secret && !readable }
    }
}

verus_fn! {
    /// The bits of a field under `policy` in a visible row whose audience
    /// holds `rights`, where a capability field's ability has dense `slot`
    /// in the table `rights` is numbered by (a slot past the table when the
    /// table lacks it). A capability field is disclosed only with its own
    /// domain ability. A secret field is always disclosed as its summary,
    /// released for revealing with reveal, and sealed without it.
    pub(crate) fn field_bits(policy: FieldPolicy, rights: Mask, slot: u16) -> (bits: FieldBits);
    ensures {
        bits == bits_of(policy, rights, slot),
        bits.revealable ==> bits.disclosed && !bits.sealed,
        bits.sealed ==> bits.disclosed,
    }
    body {
        match policy {
            FieldPolicy::Open => FieldBits { disclosed: true, revealable: false, sealed: false },
            FieldPolicy::Sensitive => {
                let read_sensitive = holds_builtin(rights, READ_SENSITIVE_BIT);
                FieldBits { disclosed: read_sensitive, revealable: false, sealed: false }
            }
            FieldPolicy::Capability(_) => {
                let capable = holds_slot(rights, slot);
                FieldBits { disclosed: capable, revealable: false, sealed: false }
            }
            FieldPolicy::Secret => {
                let may_reveal = holds_builtin(rights, REVEAL_BIT);
                FieldBits { disclosed: true, revealable: may_reveal, sealed: !may_reveal }
            }
        }
    }
}

verus_fn! {
    /// What the audience may observe of a field of a row that is `visible`
    /// or not, with `bits`. A hidden row's fields and an undisclosed field
    /// are withheld; a sealed secret shows its summary only; nothing but a
    /// readable field yields its value, its envelope or whether it is set.
    pub(crate) fn field_access(visible: bool, bits: FieldBits) -> (access: FieldAccess);
    ensures {
        !visible || !bits.disclosed ==> access == FieldAccess::Withheld,
        access == FieldAccess::Sealed ==> visible && bits.disclosed && bits.sealed,
        (access == FieldAccess::Observed || access == FieldAccess::Revealable)
            <==> visible && bits.disclosed && !bits.sealed,
        forall|policy: FieldPolicy, rights: Mask, slot: u16|
            #[trigger] bits_of(policy, rights, slot) == bits
            ==> (access == FieldAccess::Observed
                    <==> visible && policy != FieldPolicy::Secret && readable(policy, rights, slot))
                && (access == FieldAccess::Revealable
                    <==> visible && policy == FieldPolicy::Secret && readable(policy, rights, slot))
                && (access == FieldAccess::Sealed
                    <==> visible && policy == FieldPolicy::Secret && !readable(policy, rights, slot)),
    }
    body {
        if !visible || !bits.disclosed {
            FieldAccess::Withheld
        } else if bits.sealed {
            FieldAccess::Sealed
        } else if bits.revealable {
            FieldAccess::Revealable
        } else {
            FieldAccess::Observed
        }
    }
}

verus_fn! {
    /// How a field of a visible row is projected under `policy`, given its
    /// [`field_access`] and whether its stored value is a sealed secret.
    /// Only an observed field shows its value and only a revealable one
    /// releases its envelope; a sealed secret shows its summary at most.
    pub(crate) fn field_view(access: FieldAccess, policy: FieldPolicy, sealed_value: bool) -> (view: FieldView);
    ensures {
        access == FieldAccess::Withheld ==> view == FieldView::Withheld,
        view == FieldView::Plain
            ==> access == FieldAccess::Observed && policy != FieldPolicy::Secret && !sealed_value,
        view == FieldView::Revealable
            ==> access == FieldAccess::Revealable && policy == FieldPolicy::Secret && sealed_value,
        view == FieldView::Redacted
            ==> access != FieldAccess::Withheld && access != FieldAccess::Revealable
                && policy == FieldPolicy::Secret && sealed_value,
        policy == FieldPolicy::Secret && sealed_value && access == FieldAccess::Revealable
            ==> view == FieldView::Revealable,
        policy == FieldPolicy::Secret && sealed_value && access == FieldAccess::Sealed
            ==> view == FieldView::Redacted,
        policy != FieldPolicy::Secret && !sealed_value && access == FieldAccess::Observed
            ==> view == FieldView::Plain,
    }
    body {
        if matches!(access, FieldAccess::Withheld) {
            FieldView::Withheld
        } else if matches!(policy, FieldPolicy::Secret) {
            if !sealed_value {
                FieldView::Unsealed
            } else if matches!(access, FieldAccess::Revealable) {
                FieldView::Revealable
            } else {
                FieldView::Redacted
            }
        } else if sealed_value {
            FieldView::Misplaced
        } else if matches!(access, FieldAccess::Observed) {
            FieldView::Plain
        } else {
            FieldView::Withheld
        }
    }
}

impl FieldPolicy {
    verus_fn! {
        /// Whether this field may determine an observation released on row access alone.
        pub const fn is_open(self) -> (open: bool);
        ensures {
            open <==> self == FieldPolicy::Open,
        }
        body { matches!(self, Self::Open) }
    }
}
