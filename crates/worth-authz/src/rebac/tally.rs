//! The rights live grants allow and deny over a set of targets, the rights
//! a conflict of interest withholds, and the decision they make.

use super::abilities::Need;
use super::{Access, Decision, DenialReason};
use crate::facts::{Grant, GrantEffect, GrantTarget, PurposeId, Rights};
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

impl Access<'_> {
    /// Folds every live grant on `targets` held by one of the subjects.
    pub(super) fn tally(&self, targets: &[GrantTarget]) -> Tally {
        let mut grants = Vec::new();
        targets.iter().fold(Tally::default(), |tally, &target| {
            tally.union(self.target_tally(target, &mut grants))
        })
    }

    /// The live grants on exactly `target` held by one of the subjects, read
    /// through the caller's reusable `grants` buffer.
    pub(super) fn target_tally(&self, target: GrantTarget, grants: &mut Vec<Grant>) -> Tally {
        grants.clear();
        self.authorizer
            .facts()
            .grants_for(target, &self.subjects, grants);
        self.fold_grants(target, grants)
    }

    pub(super) fn fold_grants(&self, target: GrantTarget, grants: &[Grant]) -> Tally {
        grants.iter().fold(Tally::default(), |tally, grant| {
            tally.with_rights(grant.effect(), self.live_mask(target, grant))
        })
    }

    /// The mask of what `grant` holds on `target` for the audience right
    /// now: nothing unless it is live, open to the audience's purpose and
    /// branch, held by a subject, and its delegation chain stands.
    pub(super) fn live_mask(&self, target: GrantTarget, grant: &Grant) -> Mask {
        let at = self.audience.at();
        if grant.target() != target
            || !grant.is_live_at(at)
            || !grant.applies_to(self.audience.purpose())
            || !grant.applies_on(self.audience.branch())
            || !self.subjects.contains(&grant.subject())
            || matches!(target,GrantTarget::Branch(branch) if !grant.applies_on(branch))
        {
            return Mask::default();
        }
        let held = match grant.parent_grant() {
            None => self.table().mask(grant.rights_ref()),
            Some(_) => (self.authorizer.delegated_rights(grant, at))
                .map_or(Mask::default(), |rights| self.table().mask(&rights)),
        };
        self.opened(grant.effect(), grant.purpose(), held)
    }

    /// The part of `held` a grant or path rule of `effect` bound to
    /// `purpose` contributes: a deny all of it, an allow bound to a purpose
    /// no right that changes anything. A domain ability it holds opens the
    /// fields that ability guards, but none [acted on](Access::acting). So
    /// an audience reads for its purpose and writes as it would for none.
    pub(super) fn opened(
        &self,
        effect: GrantEffect,
        purpose: Option<PurposeId>,
        held: Mask,
    ) -> Mask {
        let table = self.table();
        match (effect, purpose) {
            (GrantEffect::Allow, Some(_)) if self.acting => {
                held.intersect(table.mask(&Rights::DISCLOSING))
            }
            (GrantEffect::Allow, Some(_)) => held.without(table.mask(&Rights::CHANGING)),
            (GrantEffect::Allow, None) | (GrantEffect::Deny, _) => held,
        }
    }
}
