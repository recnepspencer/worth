//! The rights live grants allow and deny over a set of targets, the rights
//! a conflict of interest withholds, and the decision they make.

use super::abilities::Need;
use super::{Decision, DenialReason};
use crate::facts::GrantEffect;
pub(crate) use crate::kernel::Tally;
use crate::kernel::{tally_union, Mask};

impl Tally {
    /// Allowed rights less denied and conflicted ones.
    pub(super) fn effective(self) -> Mask {
        self.allow.without(self.deny).without(self.conflict)
    }

    /// Both tallies folded: a union of each component, so folding does not
    /// depend on visit order or on a target counted twice, and it is
    /// deny-free exactly when both are.
    #[must_use]
    pub(crate) fn union(self, other: Self) -> Self {
        tally_union(self, other)
    }

    /// The tally with a grant of `effect` holding `rights` folded in.
    #[must_use]
    pub(crate) fn with_rights(self, effect: GrantEffect, rights: Mask) -> Self {
        match effect {
            GrantEffect::Allow => Self {
                allow: self.allow.union(rights),
                ..self
            },
            GrantEffect::Deny => Self {
                deny: self.deny.union(rights),
                ..self
            },
        }
    }

    /// The tally with `rights` withheld by a conflict of interest.
    #[must_use]
    pub(super) fn with_conflict(self, rights: Mask) -> Self {
        Self {
            conflict: self.conflict.union(rights),
            ..self
        }
    }

    /// Deny of any needed right dominates allow; no allow covering every
    /// needed right is a denial too (and a needed domain ability the policy
    /// does not declare is never allowed), and it is reported before any
    /// conflict of interest, so an audience without the baseline rights
    /// learns nothing about which conflicts exist. Only an audience that
    /// holds every needed right hears that a conflict withholds one.
    pub(crate) fn decide(self, needed: Need) -> Decision {
        if !self.deny.intersect(needed.mask).is_empty() {
            Decision::Denied(DenialReason::ExplicitDeny)
        } else if needed.undeclared || !self.allow.covers(needed.mask) {
            Decision::Denied(DenialReason::NotGranted)
        } else if !self.conflict.intersect(needed.mask).is_empty() {
            Decision::Denied(DenialReason::ConflictOfInterest)
        } else {
            Decision::Allowed
        }
    }
}
