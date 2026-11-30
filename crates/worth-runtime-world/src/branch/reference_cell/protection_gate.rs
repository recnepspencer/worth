//! Whether one move of one reference is allowed, decided under the reference's
//! lock against what the reference is at that instant.
use worth_execution::report::Disposition::{Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::{AfterBasisAdvance, WithFreshAuthority};
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};

/// The rules that protect one branch reference.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BranchProtection {
    forbid_direct_writes: bool,
    forbid_delete: bool,
    require_merge_ability: bool,
    require_bound_review_packet: bool,
}

impl BranchProtection {
    /// No rules yet. Each method adds one.
    pub const fn protected() -> Self {
        Self {
            forbid_direct_writes: false,
            forbid_delete: false,
            require_merge_ability: false,
            require_bound_review_packet: false,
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

    /// The canonical one-byte form. Unknown bits name no protection.
    pub const fn bits(self) -> u8 {
        self.forbid_direct_writes as u8
            | (self.forbid_delete as u8) << 1
            | (self.require_merge_ability as u8) << 2
            | (self.require_bound_review_packet as u8) << 3
    }

    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits > 0b1111 {
            return None;
        }
        Some(Self {
            forbid_direct_writes: bits & 1 != 0,
            forbid_delete: bits & 2 != 0,
            require_merge_ability: bits & 4 != 0,
            require_bound_review_packet: bits & 8 != 0,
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchProtectionDenial {
    /// The reference is a tag, which never moves and never ends.
    ImmutableTag,
    DirectWriteForbidden,
    DeleteForbidden,
    MergeAbilityRequired,
    BoundReviewRequired,
    AdministerAbilityRequired,
    /// The decision was made for a different reference, revision, kind or Home.
    PermitMismatch,
    /// The protection changed after the decision.
    StaleProtectionEpoch,
    /// The authority it was decided on changed after the decision.
    StaleAuthority,
    /// No authorization owner is installed, or another one decided.
    UnrecognizedAuthority,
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
/// is the serving root and the root is not moving.
pub(crate) fn verify_move_permit(
    reference: MovedReference,
    kind: ReferenceMoveKind,
    decision: Option<&ReferenceMoveDecision>,
    serving_revision: impl FnOnce(u64) -> Option<u64>,
) -> Result<(), BranchProtectionDenial> {
    use BranchProtectionDenial as Denial;
    if reference.tagged {
        return Err(Denial::ImmutableTag);
    }
    if let Some(decision) = decision {
        let scope = &decision.scope;
        if scope.ref_incarnation != reference.ref_incarnation
            || scope.expected_revision != reference.revision
            || scope.move_kind != kind
        {
            return Err(Denial::PermitMismatch);
        }
        if scope.protection_epoch != reference.protection.epoch {
            return Err(Denial::StaleProtectionEpoch);
        }
        if serving_revision(scope.authority_ref) != Some(scope.auth_epoch) {
            return Err(Denial::StaleAuthority);
        }
    }
    let abilities = decision
        .map(|decision| decision.abilities)
        .unwrap_or_default();
    let rules = reference.protection.rules;
    match kind {
        ReferenceMoveKind::Write if rules.forbid_direct_writes => Err(Denial::DirectWriteForbidden),
        ReferenceMoveKind::Retire if rules.forbid_delete => Err(Denial::DeleteForbidden),
        ReferenceMoveKind::Merge | ReferenceMoveKind::FastForward => {
            if (rules.forbid_direct_writes || rules.require_merge_ability) && !abilities.merge {
                Err(Denial::MergeAbilityRequired)
            } else if rules.require_bound_review_packet && !abilities.bound_review {
                Err(Denial::BoundReviewRequired)
            } else {
                Ok(())
            }
        }
        ReferenceMoveKind::Administer if !abilities.administer => {
            Err(Denial::AdministerAbilityRequired)
        }
        ReferenceMoveKind::Write | ReferenceMoveKind::Retire | ReferenceMoveKind::Administer => {
            Ok(())
        }
    }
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
    Self::AdministerAbilityRequired => (
        "administer_ability_required",
        "Changing a branch's protection requires its administration ability.",
        (Authorization, Reauthorize)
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
