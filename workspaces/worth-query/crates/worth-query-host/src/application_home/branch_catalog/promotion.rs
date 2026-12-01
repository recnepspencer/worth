//! Promoting a fork's changes into a branch of its Home, and learning a lost
//! promotion's fate from the destination alone.
//!
//! The key is the destination's, allocated before anything moves and bound to
//! the fork, its head, the target and the revision. The promotion is one merge
//! commit of the target whose records are the target's own: discarding the
//! fork afterwards takes nothing the target reads. Its fate is recorded in the
//! destination's custody, so recovering it needs no fork.

use worth_execution::report::{DenialClass, Reportable as _};
use worth_query_execution::facade::application_home_integration::{
    home_product_branch, merge_branch, observe_branch_revision,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryMergeOutcome, WorthQueryMergeResolutions,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_store_application::{
    HomeCommitProvenanceKind, HomePromotionEntry, HomePromotionFate, HomePromotionIntent,
    HomePromotionKey,
};

use super::audit_trail::{AuditedOutcome, BranchAuditOperation, BranchLabel};
use super::decision::{operate, BranchOperation};
use super::{BranchAbility, BranchDenial, ProductRevision};
use crate::application_home::environment_fork::{Fork, Promotable, SessionBranches};
use crate::program::InstallableProgram;
use worth_proof::ReferenceMoveKind;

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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PromotionSettlement {
    revision: ProductRevision,
}

impl PromotionSettlement {
    pub const fn settled_revision(&self) -> ProductRevision {
        self.revision
    }
}

impl AuditedOutcome for PromotionSettlement {
    fn audited_revision(&self) -> Option<ProductRevision> {
        Some(self.revision)
    }
}

/// What the destination recorded for a key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PromotionFate {
    Settled(ProductRevision),
    /// Nothing of it was committed, and nothing of it ever will be.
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
            let key = operation
                .custody()
                .allocate_promotion(operation.execution, intent)?;
            Ok(PromotionKey(key))
        })
    }

    /// Merge `fork`'s head into `into` at `expected` under `key`, admitting every
    /// change again as this Session's principal. Promoting again under the key
    /// returns where the first promotion landed.
    pub fn promote_from_fork<Posture>(
        &self,
        fork: &Fork<P, Posture, Promotable>,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        key: PromotionKey,
    ) -> Result<PromotionSettlement, BranchDenial> {
        let (fork_branch, _) = fork.promoted_branch();
        operate(self.session, |operation| {
            let label = BranchLabel::Branch(into);
            operation.audited(BranchAuditOperation::PromoteFromFork, label, || {
                operation.promote(fork_branch, into, expected, key.0)
            })
        })
    }

    /// The fate the destination recorded for `key`. Needs no fork: it holds
    /// after the fork is discarded and its storage reclaimed.
    pub fn recover_promotion(&self, key: PromotionKey) -> Result<PromotionFate, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let _turn = operation.session.home.environments().lifecycle();
            let entry = operation.custody().promotion(key.0)?;
            let fate = match entry.fate {
                HomePromotionFate::Allocated => {
                    operation
                        .custody()
                        .void_promotion(operation.execution, key.0)?;
                    HomePromotionFate::NotCommitted
                }
                HomePromotionFate::Settling => operation.recover_promoted(&entry)?,
                fate => fate,
            };
            Ok(match fate {
                HomePromotionFate::Settled { revision, .. } => {
                    PromotionFate::Settled(ProductRevision(revision))
                }
                _ => PromotionFate::NotCommitted,
            })
        })
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn promote(
        &self,
        fork_branch: WorthQueryProductBranch,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        key: HomePromotionKey,
    ) -> Result<PromotionSettlement, BranchDenial> {
        self.admit_whole()?;
        // One settlement or recovery at a time, so a recovery never voids a
        // promotion this process is still settling.
        let _turn = self.session.home.environments().lifecycle();
        let entry = loop {
            let entry = self.custody().promotion(key)?;
            match entry.fate {
                HomePromotionFate::Allocated => break entry,
                HomePromotionFate::Settling => drop(self.recover_promoted(&entry)?),
                HomePromotionFate::Settled { revision, .. } => {
                    let revision = ProductRevision(revision);
                    return Ok(PromotionSettlement { revision });
                }
                HomePromotionFate::NotCommitted => return Err(BranchDenial::PromotionSettled),
            }
        };
        let (target, source) = self.promoted_heads(&entry, fork_branch, into, expected)?;
        self.import(&entry, &target, &source)
    }

    /// The target and fork heads, while they are the ones the key was allocated for.
    fn promoted_heads(
        &self,
        entry: &HomePromotionEntry,
        fork_branch: WorthQueryProductBranch,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
    ) -> Result<(ProductBranchObservation, ProductBranchObservation), BranchDenial> {
        let intent = &entry.intent;
        let named = (
            fork_branch.occurrence_ordinal(),
            into.occurrence_ordinal(),
            expected.get(),
        );
        if named
            != (
                intent.fork_branch,
                intent.target_branch,
                intent.expected_revision,
            )
        {
            return Err(BranchDenial::PromotionKeyMismatch);
        }
        self.refuse_fork_branch(into)?;
        let source = self.observe(fork_branch)?;
        if source.selected_commit().ordinal() != intent.fork_commit {
            return Err(BranchDenial::PromotedForkMoved);
        }
        let target = self.observe(into)?;
        if target.reference_generation().get() != expected.get() {
            return Err(BranchDenial::Moved);
        }
        Ok((target, source))
    }

    /// Record that the import began, merge the fork head into the target as the
    /// operation's principal, and record where it landed or that it did not.
    fn import(
        &self,
        entry: &HomePromotionEntry,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<PromotionSettlement, BranchDenial> {
        let key = entry.key;
        let draft = [entry.intent.fork_commit.to_le_bytes(), *b"promote\0"];
        let admitted = self.decide(target, ReferenceMoveKind::Merge, draft.as_flattened())?;
        self.custody().begin_promotion(self.execution, key)?;
        let resolutions = WorthQueryMergeResolutions::default();
        let merged = merge_branch(
            self.graph,
            self.phase,
            self.scope(),
            &P::merge_policies(),
            (target, source, &resolutions),
            &admitted,
        );
        match merged {
            Ok(WorthQueryMergeOutcome::Merged { revision, .. }) => {
                let revision = ProductRevision(revision);
                self.land_promotion(entry, revision)?;
                Ok(PromotionSettlement { revision })
            }
            // The target holds the fork already: the promotion settles where it is.
            Ok(WorthQueryMergeOutcome::AlreadyCurrent) => {
                let revision = ProductRevision(target.reference_generation().get());
                let commit = target.selected_commit().ordinal();
                (self.custody()).land_promotion(self.execution, key, (revision.get(), commit))?;
                Ok(PromotionSettlement { revision })
            }
            Ok(WorthQueryMergeOutcome::Conflicted(_)) => {
                self.custody().void_promotion(self.execution, key)?;
                Err(BranchDenial::ConflictsRemain)
            }
            // Whether it published is the target's to tell: recovery reads it.
            Err(denial) if denial.denial_class() == DenialClass::Indeterminate => {
                Err(BranchDenial::Merge(denial))
            }
            Err(denial) => {
                self.custody().void_promotion(self.execution, key)?;
                Err(BranchDenial::Merge(denial))
            }
        }
    }

    fn land_promotion(
        &self,
        entry: &HomePromotionEntry,
        revision: ProductRevision,
    ) -> Result<(), BranchDenial> {
        let intent = &entry.intent;
        let target = home_product_branch(self.occurrence_of(intent.target_branch)?);
        let landed = observe_branch_revision(self.graph, self.execution, target, revision.get())?;
        let commit = landed.selected_commit().ordinal();
        (self.custody()).land_promotion(self.execution, entry.key, (revision.get(), commit))?;
        let kind = HomeCommitProvenanceKind::Promote;
        self.record_provenance(intent.target_branch, revision, kind, intent.fork_commit)
    }

    /// Settle a promotion whose import began and whose fate was not learned. The
    /// commit after the expected revision is the promotion's exactly when it
    /// merged the promoted fork head.
    fn recover_promoted(
        &self,
        entry: &HomePromotionEntry,
    ) -> Result<HomePromotionFate, BranchDenial> {
        let intent = &entry.intent;
        let next = intent
            .expected_revision
            .checked_add(1)
            .ok_or(BranchDenial::ReviewUnreadable)?;
        let landed = match self.occurrence_of(intent.target_branch) {
            Err(BranchDenial::BranchIncarnationMismatch) => None,
            Err(cause) => return Err(cause),
            Ok(occurrence) => {
                let target = home_product_branch(occurrence);
                let head = self.observe(target)?;
                match head.reference_generation().get() > intent.expected_revision {
                    false => None,
                    true => {
                        let after =
                            observe_branch_revision(self.graph, self.execution, target, next)?;
                        let merged = after.merged_source().map(|source| source.ordinal());
                        (merged == Some(intent.fork_commit)).then_some(ProductRevision(next))
                    }
                }
            }
        };
        match landed {
            Some(revision) => self.land_promotion(entry, revision)?,
            None => self.custody().void_promotion(self.execution, entry.key)?,
        }
        Ok(self.custody().promotion(entry.key)?.fate)
    }
}
