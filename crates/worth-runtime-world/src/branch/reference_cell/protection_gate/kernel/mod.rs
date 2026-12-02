#![allow(unexpected_cfgs)]

//! The decision on one move of one protected reference.
//!
//! Plain `cargo` compiles this exact body without `vstd`, and
//! `tools/verus/run_verus.py check` proves it: no move of a tag is admitted, a
//! decided move is admitted only at the protection epoch it was decided under
//! and while its authority still serves, each rule refuses what it names, and
//! navigation is admitted only on a reference with no rules at all.

#[macro_use]
mod macros;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum BranchProtectionDenial {
        /// The reference is a tag, which never moves and never ends.
        ImmutableTag,
        DirectWriteForbidden,
        DeleteForbidden,
        MergeAbilityRequired,
        BoundReviewRequired,
        /// The bound review's approver is its proposer.
        DistinctApproverRequired,
        AdministerAbilityRequired,
        /// The reference is protected or shared, so its history only moves
        /// forward: a compensating revert replaces navigation.
        NavigationForbidden,
        /// The decision was made for a different reference, revision, kind or Home.
        PermitMismatch,
        /// The protection changed after the decision.
        StaleProtectionEpoch,
        /// The authority it was decided on changed after the decision.
        StaleAuthority,
        /// No authorization owner is installed, or another one decided.
        UnrecognizedAuthority,
    }

    /// What a move does to the reference, as its rules read it.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum GuardedMove {
        DirectWrite,
        /// A merge, or a fast-forward along first parents.
        Advance,
        Retire,
        Administer,
        /// An undo or redo step to a commit the reference already retains.
        Navigate,
    }

    /// The rules in force on the reference at this instant.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct GuardedRules {
        pub forbid_direct_writes: bool,
        pub forbid_delete: bool,
        pub require_merge_ability: bool,
        pub require_bound_review_packet: bool,
        pub require_distinct_approver: bool,
        pub share_workspace: bool,
    }

    /// A decided move, judged against the reference at this instant.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct GuardedPermit {
        /// It names this reference occurrence, revision and kind of move.
        pub same_move: bool,
        /// The protection epoch it was decided under.
        pub decided_epoch: u64,
        /// The authority it was decided on is the serving one, at that revision.
        pub authority_current: bool,
        pub merge: bool,
        pub bound_review: bool,
        pub administer: bool,
        pub distinct_approver: bool,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// A decision that still stands for this reference, at this epoch.
    pub open spec fn permit_stands(permit: Option<GuardedPermit>, epoch: u64) -> bool {
        permit matches Some(p) ==> p.same_move && p.decided_epoch == epoch && p.authority_current
    }

    /// The ability `permit` carries, or none without a decision.
    pub open spec fn holds(permit: Option<GuardedPermit>, ability: int) -> bool {
        permit matches Some(p) && (if ability == 0 { p.merge }
            else if ability == 1 { p.bound_review }
            else if ability == 2 { p.administer } else { p.distinct_approver })
    }

    pub open spec fn protection_empty(rules: GuardedRules) -> bool {
        !(rules.forbid_direct_writes || rules.forbid_delete
            || rules.require_merge_ability || rules.require_bound_review_packet
            || rules.require_distinct_approver || rules.share_workspace)
    }

    /// Custody mode is derived from the complete protection rule set.
    pub open spec fn personal(rules: GuardedRules) -> bool {
        protection_empty(rules)
    }

    /// The rules admit `kind` with what `permit` carries.
    pub open spec fn rules_admit(rules: GuardedRules, kind: GuardedMove, permit: Option<GuardedPermit>) -> bool {
        match kind {
            GuardedMove::DirectWrite => !rules.forbid_direct_writes,
            GuardedMove::Retire => !rules.forbid_delete,
            GuardedMove::Advance =>
                (!(rules.forbid_direct_writes || rules.require_merge_ability) || holds(permit, 0))
                && (!rules.require_bound_review_packet || holds(permit, 1))
                && (!rules.require_distinct_approver || holds(permit, 3)),
            GuardedMove::Administer => holds(permit, 2),
            GuardedMove::Navigate => personal(rules) && protection_empty(rules),
        }
    }
}

kernel_fn! {
    /// Admit exactly the moves the reference's rules allow now. A tag never
    /// moves; a decision is checked before the rules it carries abilities for.
    pub fn verify_move(
        tagged: bool,
        epoch: u64,
        rules: GuardedRules,
        kind: GuardedMove,
        permit: Option<GuardedPermit>,
    ) -> (verdict: Result<(), BranchProtectionDenial>);
    ensures {
        verdict.is_ok() <==> !tagged && permit_stands(permit, epoch) && rules_admit(rules, kind, permit),
        (kind is Navigate && !tagged && permit_stands(permit, epoch)) ==>
            (verdict.is_ok() <==> personal(rules) && protection_empty(rules)),
        tagged ==> verdict == Err::<(), BranchProtectionDenial>(BranchProtectionDenial::ImmutableTag),
        verdict == Err::<(), BranchProtectionDenial>(BranchProtectionDenial::StaleProtectionEpoch) ==>
            (permit matches Some(p) && p.same_move && p.decided_epoch != epoch),
        verdict == Err::<(), BranchProtectionDenial>(BranchProtectionDenial::UnrecognizedAuthority) ==> false,
    }
    body {
        if tagged {
            return Err(BranchProtectionDenial::ImmutableTag);
        }
        let (merge, bound_review, administer, distinct_approver) = match permit {
            None => (false, false, false, false),
            Some(p) => {
                if !p.same_move {
                    return Err(BranchProtectionDenial::PermitMismatch);
                }
                if p.decided_epoch != epoch {
                    return Err(BranchProtectionDenial::StaleProtectionEpoch);
                }
                if !p.authority_current {
                    return Err(BranchProtectionDenial::StaleAuthority);
                }
                (p.merge, p.bound_review, p.administer, p.distinct_approver)
            }
        };
        match kind {
            GuardedMove::DirectWrite if rules.forbid_direct_writes => {
                Err(BranchProtectionDenial::DirectWriteForbidden)
            }
            GuardedMove::Retire if rules.forbid_delete => Err(BranchProtectionDenial::DeleteForbidden),
            GuardedMove::Advance => {
                if (rules.forbid_direct_writes || rules.require_merge_ability) && !merge {
                    Err(BranchProtectionDenial::MergeAbilityRequired)
                } else if rules.require_bound_review_packet && !bound_review {
                    Err(BranchProtectionDenial::BoundReviewRequired)
                } else if rules.require_distinct_approver && !distinct_approver {
                    Err(BranchProtectionDenial::DistinctApproverRequired)
                } else {
                    Ok(())
                }
            }
            GuardedMove::Administer if !administer => {
                Err(BranchProtectionDenial::AdministerAbilityRequired)
            }
            GuardedMove::Navigate
                if rules.forbid_direct_writes
                    || rules.forbid_delete
                    || rules.require_merge_ability
                    || rules.require_bound_review_packet
                    || rules.require_distinct_approver
                    || rules.share_workspace =>
            {
                Err(BranchProtectionDenial::NavigationForbidden)
            }
            GuardedMove::DirectWrite
            | GuardedMove::Retire
            | GuardedMove::Administer
            | GuardedMove::Navigate => Ok(()),
        }
    }
}
