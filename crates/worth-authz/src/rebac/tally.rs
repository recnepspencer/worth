//! The rights live grants allow and deny over a set of targets, the rights
//! a conflict of interest withholds, and the decision they make.

use super::{Decision, DenialReason};
use crate::facts::{GrantEffect, Rights};

/// What the applicable grants over some targets allow and deny, and what
/// the policy's conflict-of-interest rules withhold. Folding is a union, so
/// a tally over a set of targets does not depend on visit order or on a
/// target being counted twice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Tally {
    pub(crate) allow: Rights,
    pub(crate) deny: Rights,
    pub(crate) conflict: Rights,
}

impl Tally {
    /// Allowed rights less denied and conflicted ones.
    pub(crate) fn effective(self) -> Rights {
        self.allow.without(self.deny).without(self.conflict)
    }

    #[must_use]
    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            allow: self.allow.union(other.allow),
            deny: self.deny.union(other.deny),
            conflict: self.conflict.union(other.conflict),
        }
    }

    /// The tally with a grant of `effect` holding `rights` folded in.
    #[must_use]
    pub(crate) fn with_rights(self, effect: GrantEffect, rights: Rights) -> Self {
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
    pub(crate) fn with_conflict(self, rights: Rights) -> Self {
        Self {
            conflict: self.conflict.union(rights),
            ..self
        }
    }

    /// Deny of any needed right dominates allow; no allow covering every
    /// needed right is a denial too, and it is reported before any conflict
    /// of interest, so an audience without the baseline rights learns
    /// nothing about which conflicts exist. Only an audience that holds
    /// every needed right hears that a conflict withholds one.
    pub(crate) fn decide(self, needed: Rights) -> Decision {
        if !self.deny.intersect(needed).is_empty() {
            Decision::Denied(DenialReason::ExplicitDeny)
        } else if !self.allow.covers(needed) {
            Decision::Denied(DenialReason::NotGranted)
        } else if !self.conflict.intersect(needed).is_empty() {
            Decision::Denied(DenialReason::ConflictOfInterest)
        } else {
            Decision::Allowed
        }
    }
}
