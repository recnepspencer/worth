//! The grant two versions of one grant row bound: the most an allow may
//! give and stay within both, and the least a denial may withhold and
//! still cover both.

use super::{Grant, GrantEffect, GrantParts};

impl Grant {
    /// The widest allow within both `self` and `other`, two allows that
    /// hold one grant id and target: it opens nothing, at any instant, on
    /// any branch or for any purpose, that either of them does not. `None`
    /// when no grant of that id opens anything within both: they name
    /// different subjects, purposes, parents or elevated branches, their
    /// windows or rights do not meet, or either is not an allow.
    ///
    /// Both are taken apart with no rest pattern, so a field added to
    /// [`Grant`] stops this compiling until it is decided here.
    pub fn allowed_by_both(&self, other: &Self) -> Option<Self> {
        let (one, two) = (self.parts(), other.parts());
        let GrantParts {
            id,
            subject,
            rights,
            target,
            effect,
            valid_from,
            expires_at,
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency,
        } = one;
        let fixed = (id, subject, target, effect, parent_grant)
            == (
                two.id,
                two.subject,
                two.target,
                two.effect,
                two.parent_grant,
            );
        let parts = GrantParts {
            id,
            subject,
            rights: rights.intersect(two.rights),
            target,
            effect,
            valid_from: valid_from.max(two.valid_from),
            expires_at: lower(expires_at, two.expires_at),
            parent_grant,
            delegable: delegable && two.delegable,
            purpose: confined(purpose, two.purpose)?,
            ceiling: lower(ceiling, two.ceiling),
            emergency: confined(emergency, two.emergency)?,
        };
        let opens = !parts.rights.is_empty()
            && (parts.valid_from.zip(parts.expires_at)).is_none_or(|(start, end)| start < end);
        (fixed && effect == GrantEffect::Allow && opens).then(|| Self::from_parts(parts))
    }

    /// A denial withholding everything `self` and `other` withhold, two
    /// denials that hold one grant id and target, over a window that spans
    /// both. `None` when they name different subjects, which one row cannot
    /// cover, either is not a denial, or together they withhold more than
    /// [`DOMAIN_CAPACITY`](super::Rights::DOMAIN_CAPACITY) domain abilities,
    /// which no one row holds. The fields that bind only allows stay as
    /// `self` has them.
    pub fn denied_by_either(&self, other: &Self) -> Option<Self> {
        let (one, two) = (self.parts(), other.parts());
        let fixed = (one.id, one.subject, one.target, one.effect)
            == (two.id, two.subject, two.target, two.effect);
        if !(fixed && one.effect == GrantEffect::Deny) {
            return None;
        }
        let GrantParts {
            id,
            subject,
            rights,
            target,
            effect,
            valid_from,
            expires_at,
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency,
        } = one;
        let spanning = GrantParts {
            id,
            subject,
            rights: rights.try_union(two.rights)?,
            target,
            effect,
            valid_from: valid_from.min(two.valid_from),
            expires_at: (expires_at.zip(two.expires_at)).map(|(a, b)| a.max(b)),
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency: emergency.filter(|_| emergency == two.emergency),
        };
        Some(Self::from_parts(spanning))
    }
}

/// The lower of two bounds, where an absent one bounds nothing.
fn lower<T: Ord>(one: Option<T>, two: Option<T>) -> Option<T> {
    match (one, two) {
        (Some(one), Some(two)) => Some(one.min(two)),
        (bound, None) | (None, bound) => bound,
    }
}

/// What both admit of a field that confines a grant when set: `None` when
/// they confine it differently, so nothing is left.
fn confined<T: PartialEq>(one: Option<T>, two: Option<T>) -> Option<Option<T>> {
    match (one, two) {
        (Some(one), Some(two)) => (one == two).then_some(Some(one)),
        (only, None) | (None, only) => Some(only),
    }
}
