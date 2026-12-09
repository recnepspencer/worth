//! The rights live grants allow and deny over a set of targets, and the
//! decision they make.

use super::{Decision, DenialReason};
use crate::facts::{Grant, GrantEffect, Rights};

/// What the applicable grants over some targets allow and deny. Folding is a
/// union, so a tally over a set of targets does not depend on visit order or
/// on a target being counted twice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Tally {
    pub(crate) allow: Rights,
    pub(crate) deny: Rights,
}

impl Tally {
    /// Allowed rights less denied ones.
    pub(crate) fn effective(self) -> Rights {
        self.allow.without(self.deny)
    }

    #[must_use]
    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            allow: self.allow.union(other.allow),
            deny: self.deny.union(other.deny),
        }
    }

    #[must_use]
    pub(crate) fn with_grant(self, grant: &Grant) -> Self {
        match grant.effect() {
            GrantEffect::Allow => Self {
                allow: self.allow.union(grant.rights()),
                ..self
            },
            GrantEffect::Deny => Self {
                deny: self.deny.union(grant.rights()),
                ..self
            },
        }
    }

    /// Deny of any needed right dominates allow; no allow covering every
    /// needed right is a denial too.
    pub(crate) fn decide(self, needed: Rights) -> Decision {
        if !self.deny.intersect(needed).is_empty() {
            Decision::Denied(DenialReason::ExplicitDeny)
        } else if self.allow.covers(needed) {
            Decision::Allowed
        } else {
            Decision::Denied(DenialReason::NotGranted)
        }
    }
}
