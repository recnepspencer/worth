//! What a visible row discloses of each field, and what an accessor may
//! show of it.
//!
//! The audience may observe a field's value, or whether an optional field
//! is set, exactly when its policy lets the audience's rights read it: an
//! open field always, a sensitive one with read-sensitive, and a secret one
//! only with reveal. A secret field the audience may not reveal is sealed:
//! it shows its summary and nothing else, never its value and never
//! whether an optional secret is set.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// What a visible row discloses of one field.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub enum FieldPolicy {
        /// Disclosed whenever the row is visible.
        Open,
        /// Disclosed only with [`Ability::ReadSensitive`](crate::Ability::ReadSensitive);
        /// otherwise withheld.
        Sensitive,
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
    /// Whether a visible row's audience may observe the field's value, or
    /// whether it is set.
    pub(crate) open spec fn readable(policy: FieldPolicy, read_sensitive: bool, may_reveal: bool) -> bool {
        match policy {
            FieldPolicy::Open => true,
            FieldPolicy::Sensitive => read_sensitive,
            FieldPolicy::Secret => may_reveal,
        }
    }

    /// The bits a visible row's field holds under `policy`.
    pub(crate) open spec fn bits_of(policy: FieldPolicy, read_sensitive: bool, may_reveal: bool) -> FieldBits {
        let secret = policy == FieldPolicy::Secret;
        let readable = readable(policy, read_sensitive, may_reveal);
        FieldBits { disclosed: readable || secret, revealable: secret && readable, sealed: secret && !readable }
    }
}

verus_fn! {
    /// The bits of a field under `policy` in a visible row whose audience
    /// holds read-sensitive and reveal as given. A secret field is always
    /// disclosed as its summary, released for revealing with reveal, and
    /// sealed without it.
    pub(crate) fn field_bits(policy: FieldPolicy, read_sensitive: bool, may_reveal: bool) -> (bits: FieldBits);
    ensures {
        bits == bits_of(policy, read_sensitive, may_reveal),
        bits.revealable ==> bits.disclosed && !bits.sealed,
        bits.sealed ==> bits.disclosed,
    }
    body {
        match policy {
            FieldPolicy::Open => FieldBits { disclosed: true, revealable: false, sealed: false },
            FieldPolicy::Sensitive => FieldBits { disclosed: read_sensitive, revealable: false, sealed: false },
            FieldPolicy::Secret => FieldBits { disclosed: true, revealable: may_reveal, sealed: !may_reveal },
        }
    }
}

verus_fn! {
    /// Whether an optional field's presence may be observed: the row is
    /// visible and the field disclosed and not sealed. A sealed secret is
    /// withheld, set or not.
    pub(crate) fn observes_presence(visible: bool, bits: FieldBits) -> (observed: bool);
    ensures {
        observed ==> visible && bits.disclosed && !bits.sealed,
        forall|policy: FieldPolicy, read_sensitive: bool, may_reveal: bool|
            #[trigger] bits_of(policy, read_sensitive, may_reveal) == bits
            ==> (observed <==> visible && readable(policy, read_sensitive, may_reveal)),
    }
    body {
        visible && bits.disclosed && !bits.sealed
    }
}

verus_fn! {
    /// How a field of a visible row is projected under `policy`, given
    /// whether its stored value is a sealed secret. Only a readable field
    /// shows its value or releases its envelope; a sealed one shows its
    /// summary at most.
    pub(crate) fn field_view(bits: FieldBits, policy: FieldPolicy, sealed_value: bool) -> (view: FieldView);
    ensures {
        !bits.disclosed ==> view == FieldView::Withheld,
        view == FieldView::Plain ==> policy != FieldPolicy::Secret && !sealed_value,
        view == FieldView::Revealable || view == FieldView::Redacted
            ==> policy == FieldPolicy::Secret && sealed_value,
        forall|read_sensitive: bool, may_reveal: bool|
            #[trigger] bits_of(policy, read_sensitive, may_reveal) == bits
            ==> ((view == FieldView::Plain || view == FieldView::Revealable)
                ==> readable(policy, read_sensitive, may_reveal)),
        forall|read_sensitive: bool, may_reveal: bool|
            #[trigger] bits_of(policy, read_sensitive, may_reveal) == bits
            && policy == FieldPolicy::Secret && sealed_value
            ==> (view == FieldView::Revealable <==> may_reveal) && (view == FieldView::Redacted <==> !may_reveal),
    }
    body {
        if !bits.disclosed {
            FieldView::Withheld
        } else if matches!(policy, FieldPolicy::Secret) {
            if !sealed_value {
                FieldView::Unsealed
            } else if bits.revealable && !bits.sealed {
                FieldView::Revealable
            } else {
                FieldView::Redacted
            }
        } else if sealed_value {
            FieldView::Misplaced
        } else {
            FieldView::Plain
        }
    }
}
