//! Whether one move of one reference is allowed, decided under the reference's
//! lock against what the reference is at that instant.
use worth_execution::report::Disposition::{Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::{AfterBasisAdvance, WithFreshAuthority};
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};

mod kernel;

pub use kernel::BranchProtectionDenial;
use kernel::{verify_move, GuardedMove, GuardedPermit, GuardedRules};

/// The rules that protect one branch reference.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BranchProtection {
    forbid_direct_writes: bool,
    forbid_delete: bool,
    require_merge_ability: bool,
    require_bound_review_packet: bool,
    require_distinct_approver: bool,
    share_workspace: bool,
    forbid_merge_as_source: bool,
    forbid_merge_into: bool,
    forbid_branch_from: bool,
}

/// Whose workspace a branch is. A personal workspace undoes and redoes by
/// navigation; a shared one only moves forward, so its history changes only
/// through auditable commits such as a revert.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum WorkspaceCustodyMode {
    Personal,
    Shared,
}

impl BranchProtection {
    /// No rules yet. Each method adds one.
    pub const fn protected() -> Self {
        Self {
            forbid_direct_writes: false,
            forbid_delete: false,
            require_merge_ability: false,
            require_bound_review_packet: false,
            require_distinct_approver: false,
            share_workspace: false,
            forbid_merge_as_source: false,
            forbid_merge_into: false,
            forbid_branch_from: false,
        }
    }

    /// Refuse every move except a merge or fast-forward by a holder of the
    /// merge ability.
    pub const fn forbid_direct_writes(mut self) -> Self {
        self.forbid_direct_writes = true;
        self
    }

    /// Refuse deleting or archiving the branch.
    pub const fn forbid_delete(mut self) -> Self {
        self.forbid_delete = true;
        self
    }

    /// Merging or fast-forwarding needs the merge ability.
    pub const fn require_merge_ability(mut self) -> Self {
        self.require_merge_ability = true;
        self
    }

    /// Merging or fast-forwarding needs a draft an approved review bound.
    pub const fn require_bound_review_packet(mut self) -> Self {
        self.require_bound_review_packet = true;
        self
    }

    /// Merging or fast-forwarding needs a draft whose bound review a principal
    /// that authored none of it approved: dual control.
    pub const fn require_distinct_approver(mut self) -> Self {
        self.require_distinct_approver = true;
        self
    }

    /// Mark the branch as a shared workspace: its history only moves forward,
    /// so undo and redo by navigation are refused.
    pub const fn share_workspace(mut self) -> Self {
        self.share_workspace = true;
        self
    }

    /// Refuse using this branch as the source of a merge or cherry-pick.
    pub const fn forbid_merge_as_source(mut self) -> Self {
        self.forbid_merge_as_source = true;
        self
    }

    /// Refuse merging into this branch.
    pub const fn forbid_merge_into(mut self) -> Self {
        self.forbid_merge_into = true;
        self
    }

    /// Refuse creating a branch or environment fork from this branch.
    pub const fn forbid_branch_from(mut self) -> Self {
        self.forbid_branch_from = true;
        self
    }

    /// Any rule at all makes the branch shared: a protected branch is never
    /// a personal workspace.
    pub const fn custody_mode(self) -> WorkspaceCustodyMode {
        if self.bits() == 0 {
            WorkspaceCustodyMode::Personal
        } else {
            WorkspaceCustodyMode::Shared
        }
    }

    pub const fn shares_workspace(self) -> bool {
        self.share_workspace
    }

    pub const fn forbids_direct_writes(self) -> bool {
        self.forbid_direct_writes
    }

    pub const fn forbids_delete(self) -> bool {
        self.forbid_delete
    }

    pub const fn requires_merge_ability(self) -> bool {
        self.require_merge_ability
    }

    pub const fn requires_bound_review_packet(self) -> bool {
        self.require_bound_review_packet
    }

    pub const fn requires_distinct_approver(self) -> bool {
        self.require_distinct_approver
    }

    pub const fn forbids_merge_as_source(self) -> bool {
        self.forbid_merge_as_source
    }

    pub const fn forbids_merge_into(self) -> bool {
        self.forbid_merge_into
    }

    pub const fn forbids_branch_from(self) -> bool {
        self.forbid_branch_from
    }

    /// The protection mask. The original six rules keep their bit positions.
    pub const fn bits(self) -> u16 {
        self.forbid_direct_writes as u16
            | (self.forbid_delete as u16) << 1
            | (self.require_merge_ability as u16) << 2
            | (self.require_bound_review_packet as u16) << 3
            | (self.require_distinct_approver as u16) << 4
            | (self.share_workspace as u16) << 5
            | (self.forbid_merge_as_source as u16) << 6
            | (self.forbid_merge_into as u16) << 7
            | (self.forbid_branch_from as u16) << 8
    }

    pub const fn from_bits(bits: u16) -> Option<Self> {
        if bits > 0b1_1111_1111 {
            return None;
        }
        Some(Self {
            forbid_direct_writes: bits & 1 != 0,
            forbid_delete: bits & 2 != 0,
            require_merge_ability: bits & 4 != 0,
            require_bound_review_packet: bits & 8 != 0,
            require_distinct_approver: bits & 16 != 0,
            share_workspace: bits & 32 != 0,
            forbid_merge_as_source: bits & 64 != 0,
            forbid_merge_into: bits & 128 != 0,
            forbid_branch_from: bits & 256 != 0,
        })
    }
}

/// A branch's rules and the number of times they have changed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BranchProtectionState {
    pub rules: BranchProtection,
    /// 0 until the rules are first set. A permit for an earlier epoch is void.
    pub epoch: u64,
}

impl BranchProtectionState {
    /// Take over the protection of the reference this one replaces, and keep its
    /// own. The epoch advances past both, so a permit for either is void.
    pub(crate) fn receive(&mut self, handed: Self) {
        let merged_rules = BranchProtection::from_bits(handed.rules.bits() | self.rules.bits())
            .expect("the union contains only defined protection bits");
        let epoch = handed.epoch.max(self.epoch);
        if epoch > 0 {
            *self = Self {
                rules: merged_rules,
                epoch: epoch.saturating_add(1),
            };
        }
    }
}

/// The reference as the gate finds it, under that reference's lock.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MovedReference {
    pub(crate) ref_incarnation: u64,
    pub(crate) revision: u64,
    pub(crate) protection: BranchProtectionState,
    pub(crate) tagged: bool,
}

/// Admit exactly the moves the reference's rules allow now.
///
/// `serving_revision` returns the revision only while the authority reference
/// is the serving root and the root is not moving. The verified kernel decides.
pub(crate) fn verify_move_permit(
    reference: MovedReference,
    kind: ReferenceMoveKind,
    decision: Option<&ReferenceMoveDecision>,
    serving_revision: impl FnOnce(u64) -> Option<u64>,
) -> Result<(), BranchProtectionDenial> {
    let epoch = reference.protection.epoch;
    let permit = decision.map(|decision| {
        let scope = &decision.scope;
        let same_move = scope.ref_incarnation == reference.ref_incarnation
            && scope.expected_revision == reference.revision
            && scope.move_kind == kind;
        // The authority is read only for a decision the epoch still admits.
        let authority_current = same_move
            && scope.protection_epoch == epoch
            && serving_revision(scope.authority_ref) == Some(scope.auth_epoch);
        GuardedPermit {
            same_move,
            decided_epoch: scope.protection_epoch,
            authority_current,
            merge: decision.abilities.merge,
            bound_review: decision.abilities.bound_review,
            administer: decision.abilities.administer,
            distinct_approver: decision.abilities.distinct_approver,
        }
    });
    let rules = reference.protection.rules;
    let rules = GuardedRules {
        forbid_direct_writes: rules.forbid_direct_writes,
        forbid_delete: rules.forbid_delete,
        require_merge_ability: rules.require_merge_ability,
        require_bound_review_packet: rules.require_bound_review_packet,
        require_distinct_approver: rules.require_distinct_approver,
        share_workspace: rules.share_workspace
            || rules.forbid_merge_as_source
            || rules.forbid_merge_into
            || rules.forbid_branch_from,
    };
    let kind = match kind {
        ReferenceMoveKind::Write => GuardedMove::DirectWrite,
        ReferenceMoveKind::Merge | ReferenceMoveKind::FastForward => GuardedMove::Advance,
        ReferenceMoveKind::Retire => GuardedMove::Retire,
        ReferenceMoveKind::Administer => GuardedMove::Administer,
        ReferenceMoveKind::Navigate => GuardedMove::Navigate,
    };
    verify_move(reference.tagged, epoch, rules, kind, permit)
}

crate::denial_report::world_denial_report!(BranchProtectionDenial, "branch_protection", {
    Self::ImmutableTag => (
        "immutable_tag",
        "A tag never moves and never ends.",
        (Conflict, Final)
    ),
    Self::DirectWriteForbidden => (
        "direct_write_forbidden",
        "The branch's protection forbids direct writes.",
        (Authorization, Final)
    ),
    Self::DeleteForbidden => (
        "delete_forbidden",
        "The branch's protection forbids ending it.",
        (Authorization, Final)
    ),
    Self::MergeAbilityRequired => (
        "merge_ability_required",
        "The branch's protection requires the merge ability.",
        (Authorization, Reauthorize)
    ),
    Self::BoundReviewRequired => (
        "bound_review_required",
        "The branch's protection requires an approved review of this draft.",
        (Authorization, Reauthorize)
    ),
    Self::DistinctApproverRequired => (
        "distinct_approver_required",
        "The branch's protection requires a review approved by someone who authored none of it.",
        (Authorization, Reauthorize)
    ),
    Self::AdministerAbilityRequired => (
        "administer_ability_required",
        "Changing a branch's protection requires its administration ability.",
        (Authorization, Reauthorize)
    ),
    Self::NavigationForbidden => (
        "navigation_forbidden",
        "The branch is protected or shared, so its history only moves forward: revert instead.",
        (Authorization, Final)
    ),
    Self::PermitMismatch => (
        "permit_mismatch",
        "The decision was made for a different move.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::StaleProtectionEpoch => (
        "stale_protection_epoch",
        "The branch's protection changed after the decision.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::StaleAuthority => (
        "stale_authority",
        "The authority the decision was made on changed.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::UnrecognizedAuthority => (
        "unrecognized_authority",
        "The decision was not made by this Home's authorization owner.",
        (Authorization, Reauthorize)
    ),
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolation_rules_are_independent_and_keep_the_branch_shared() {
        let clear = BranchProtection::protected();
        let cases = [
            (clear.forbid_merge_as_source(), [true, false, false]),
            (clear.forbid_merge_into(), [false, true, false]),
            (clear.forbid_branch_from(), [false, false, true]),
        ];
        for (rules, expected) in cases {
            assert_eq!(
                [
                    rules.forbids_merge_as_source(),
                    rules.forbids_merge_into(),
                    rules.forbids_branch_from(),
                ],
                expected,
            );
            assert_eq!(BranchProtection::from_bits(rules.bits()), Some(rules));
            let reference = MovedReference {
                ref_incarnation: 1,
                revision: 1,
                protection: BranchProtectionState { rules, epoch: 1 },
                tagged: false,
            };
            assert_eq!(
                verify_move_permit(reference, ReferenceMoveKind::Navigate, None, |_| None),
                Err(BranchProtectionDenial::NavigationForbidden),
            );
            assert_eq!(
                verify_move_permit(reference, ReferenceMoveKind::Write, None, |_| None),
                Ok(()),
            );
        }
    }

    #[test]
    fn original_protection_masks_default_to_no_isolation() {
        for mask in 0..64 {
            let rules = BranchProtection::from_bits(mask).unwrap();
            assert_eq!(rules.bits(), mask);
            assert!(!rules.forbids_merge_as_source());
            assert!(!rules.forbids_merge_into());
            assert!(!rules.forbids_branch_from());
        }
        assert_eq!(BranchProtection::from_bits(1 << 9), None);
    }
}
