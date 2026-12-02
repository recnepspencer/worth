//! Promoting a fork's changes into a branch of its Home, and learning a lost
//! promotion's fate from the destination alone.
//!
//! The key is the destination's, allocated before anything moves and bound to
//! the fork, its head, the target and the revision. The promotion is one merge
//! commit of the target whose records are the target's own: discarding the
//! fork afterwards takes nothing the target reads. Its fate is recorded in the
//! destination's custody, so recovering it needs no fork.

use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution::facade::application_home_integration::home_product_branch;
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_store_application::{HomePromotionFate, HomePromotionIntent, HomePromotionKey};

use super::audit_trail::{AuditedOutcome, BranchAuditOperation, BranchLabel};
use super::decision::{operate, BranchOperation};
use super::recomputation::{Owed, RecomputedOutput, RecomputedOutputs};
use super::{BranchAbility, BranchDenial, ProductRevision};
use crate::application_home::environment_fork::{Fork, Promotable, SessionBranches};
use crate::program::InstallableProgram;

mod import;

/// Where a draft landed, its commit, any coupled outputs settled with it, and
/// any remaining uncoupled outputs left to derive again.
pub(super) struct LandedDraft {
    pub(super) revision: ProductRevision,
    pub(super) commit: Option<HistoryRefValue>,
    pub(super) derived: Owed,
    pub(super) recomputed: RecomputedOutputs,
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// A draft that landed on `branch` at `revision`. One that had landed
    /// already, before this call, owes what its settlement set aside, read
    /// again from the branch's history.
    pub(super) fn landed(
        &self,
        branch: WorthQueryProductBranch,
        revision: ProductRevision,
        derived: Owed,
        recomputed: RecomputedOutputs,
    ) -> LandedDraft {
        LandedDraft {
            revision,
            commit: self.disclose_at(branch, revision),
            derived,
            recomputed,
        }
    }
}

/// The destination's identity for one promotion.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PromotionKey(HomePromotionKey);

impl PromotionKey {
    pub const fn bytes(&self) -> [u8; 32] {
        self.0 .0
    }

    /// A key a caller kept. One its destination never allocated refuses.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(HomePromotionKey(bytes))
    }
}

/// A promotion the destination settled.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PromotionSettlement {
    revision: ProductRevision,
    commit: Option<HistoryRefValue>,
    recomputed: RecomputedOutputs,
}

impl PromotionSettlement {
    /// The promotion's merge commit, as disclosed, absent only where the
    /// target's history could not be read once it settled.
    pub const fn settled_commit(&self) -> Option<&HistoryRefValue> {
        self.commit.as_ref()
    }

    /// Each output the promotion derived again on its target.
    pub fn recomputed_outputs(&self) -> &[RecomputedOutput] {
        self.recomputed.recomputed()
    }

    /// What the promotion derived again, and what it left out of date.
    pub const fn recomputation(&self) -> &RecomputedOutputs {
        &self.recomputed
    }

    /// The target's revision once what the promotion set aside was derived
    /// again: the one its next move expects.
    pub const fn settled_revision(&self) -> ProductRevision {
        self.revision
    }
}

impl AuditedOutcome for LandedDraft {
    fn audited_revision(&self) -> Option<ProductRevision> {
        Some(self.revision)
    }
}

/// What the destination recorded for a key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PromotionFate {
    Settled(ProductRevision),
    /// Nothing of it is committed yet; the key may still settle it.
    Pending,
    /// The promotion was withdrawn. Nothing of it was committed, and nothing of
    /// it ever will be.
    NotCommitted,
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Allocate the key a promotion of `fork`'s head into `into` at `expected`
    /// settles under, before anything moves.
    pub fn allocate_promotion_key<Posture>(
        &self,
        fork: &Fork<P, Posture, Promotable>,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
    ) -> Result<PromotionKey, BranchDenial> {
        let (fork_branch, fork_id) = fork.promoted_branch();
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            operation.refuse_fork_branch(into)?;
            let head = operation.observe(fork_branch)?;
            let intent = HomePromotionIntent {
                fork: fork_id,
                fork_branch: fork_branch.occurrence_ordinal(),
                fork_revision: head.reference_generation().get(),
                fork_commit: head.selected_commit().ordinal(),
                target_branch: into.occurrence_ordinal(),
                expected_revision: expected.get(),
                options: [0; 32],
                principal: operation.custody_principal(),
            };
            let custody = operation.custody();
            Ok(PromotionKey(
                custody.allocate_promotion(operation.execution, intent)?,
            ))
        })
    }

    /// Merge `fork`'s head into `into` at `expected` under `key`. Every change the
    /// fork made is admitted again under the promoting principal's live
    /// authority before anything is recorded or moves: the merge ability, or the
    /// program's reach over each record the fork touched, asked once more where
    /// the move is decided. A principal outside that reach is refused with
    /// `RebacReachInsufficient`. Promoting again under the key returns where the
    /// first promotion landed. A promotion that conflicts, or is otherwise refused
    /// before it lands, keeps its key allocated to settle later.
    ///
    /// Only a promotable fork promotes, so nothing promotes a dry run:
    ///
    /// ```
    /// use worth_query_host::facade::branches::{ProductRevision, PromotionKey};
    /// use worth_query_host::facade::forks::{Fork, Promotable, Sandboxed};
    /// use worth_query_host::{InstallableProgram, Session};
    /// fn promote<P: InstallableProgram>(
    ///     approver: &Session<'_, P>,
    ///     fork: &Fork<P, Sandboxed, Promotable>,
    ///     expected: ProductRevision,
    ///     key: PromotionKey,
    /// ) {
    ///     let _ = approver.branches().promote_from_fork(fork, approver.branch(), expected, key);
    /// }
    /// ```
    ///
    /// ```compile_fail,E0308
    /// use worth_query_host::facade::branches::{ProductRevision, PromotionKey};
    /// use worth_query_host::facade::forks::{DryRunOnly, Fork, Sandboxed};
    /// use worth_query_host::{InstallableProgram, Session};
    /// fn promote<P: InstallableProgram>(
    ///     approver: &Session<'_, P>,
    ///     fork: &Fork<P, Sandboxed, DryRunOnly>,
    ///     expected: ProductRevision,
    ///     key: PromotionKey,
    /// ) {
    ///     let _ = approver.branches().promote_from_fork(fork, approver.branch(), expected, key);
    /// }
    /// ```
    pub fn promote_from_fork<Posture>(
        &self,
        fork: &Fork<P, Posture, Promotable>,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        key: PromotionKey,
    ) -> Result<PromotionSettlement, BranchDenial> {
        let (fork_branch, _) = fork.promoted_branch();
        let landed = operate(self.session, |operation| {
            let label = BranchLabel::Branch(into);
            operation.audited(BranchAuditOperation::PromoteFromFork, label, || {
                operation.promote(fork_branch, into, expected, key.0)
            })
        })?;
        let recomputed = self.derive_remaining(into, landed.derived, landed.recomputed);
        Ok(PromotionSettlement {
            revision: recomputed.settled_revision().unwrap_or(landed.revision),
            commit: landed.commit,
            recomputed,
        })
    }

    /// The fate the destination recorded for `key`. Needs no fork: it holds
    /// after the fork is discarded and the Home reopened. An import whose fate
    /// was not learned is read from the target's history. A settled one derives
    /// again what it set aside and its target has not, and answers the
    /// target's revision once that is done.
    pub fn recover_promotion(&self, key: PromotionKey) -> Result<PromotionFate, BranchDenial> {
        let (fate, target) = operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let _turn = operation.session.home.environments().lifecycle();
            let entry = operation.custody().promotion(key.0)?;
            if let Ok(occurrence) = operation.occurrence_of(entry.intent.target_branch)
                && let Ok(observed) = operation.observe(home_product_branch(occurrence))
            {
                operation.resume_pending_settlement(&observed)?;
            }
            let fate = match entry.fate {
                HomePromotionFate::Settling => operation.recover_promoted(&entry)?,
                fate => fate,
            };
            let target = operation.occurrence_of(entry.intent.target_branch);
            Ok((fate, target.map(home_product_branch)))
        })?;
        Ok(match fate {
            HomePromotionFate::Settled { revision, .. } => {
                let landed = ProductRevision(revision);
                let derived = target.map(|target| self.derive_again(target, Owed::Settled));
                let settled = derived.ok().and_then(|derived| derived.settled_revision());
                PromotionFate::Settled(settled.unwrap_or(landed))
            }
            HomePromotionFate::Allocated | HomePromotionFate::Settling => PromotionFate::Pending,
            HomePromotionFate::NotCommitted => PromotionFate::NotCommitted,
        })
    }

    /// Withdraw a promotion nothing of which is committed. Needs the merge
    /// ability; its key settles nothing afterwards.
    pub fn cancel_promotion(&self, key: PromotionKey) -> Result<(), BranchDenial> {
        operate(self.session, |operation| {
            operation.admit_whole()?;
            let entry = operation.custody().promotion(key.0)?;
            let target = operation.occurrence_of(entry.intent.target_branch)?;
            let label = BranchLabel::Branch(home_product_branch(target));
            operation.audited(BranchAuditOperation::CancelPromotion, label, || {
                let _turn = operation.session.home.environments().lifecycle();
                operation.recover_pending_on(entry.intent.target_branch)?;
                match operation.custody().promotion(key.0)?.fate {
                    HomePromotionFate::Allocated => Ok(operation
                        .custody()
                        .void_promotion(operation.execution, key.0)?),
                    _ => Err(BranchDenial::PromotionSettled),
                }
            })
        })
    }
}
