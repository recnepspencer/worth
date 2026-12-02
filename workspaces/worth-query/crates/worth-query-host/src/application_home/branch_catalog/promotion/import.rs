//! Importing a fork's head into its target as one merge commit, once.

use worth_execution::report::{DenialClass, Reportable as _};
use worth_query_execution::facade::application_home_integration::{
    home_product_branch, merge_branch, WorthQuerySettlementCouplingContext,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryMergeOutcome, WorthQueryMergeResolutions,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_store_application::{HomePromotionEntry, HomePromotionFate, HomePromotionKey};

use super::super::decision::BranchOperation;
use super::super::reach::MergeAuthority;
use super::super::recomputation::{remaining_derived, Owed, RecomputedOutputs};
use super::super::{BranchDenial, ProductRevision};
use super::LandedDraft;
use crate::program::InstallableProgram;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    pub(super) fn promote(
        &self,
        fork_branch: WorthQueryProductBranch,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        key: HomePromotionKey,
    ) -> Result<LandedDraft, BranchDenial> {
        self.admit_merge_authority()?;
        let target_branch = self.custody().promotion(key)?.intent.target_branch;
        // One movement of a target at a time: whatever began to settle on it
        // before is settled first, this promotion included.
        let _turn = self.session.home.environments().lifecycle();
        self.recover_pending_on(target_branch)?;
        let entry = self.custody().promotion(key)?;
        match entry.fate {
            HomePromotionFate::Allocated => {}
            HomePromotionFate::Settled { revision, .. } => {
                let revision = ProductRevision(revision);
                return Ok(self.landed(
                    into,
                    revision,
                    Owed::Settled,
                    RecomputedOutputs::default(),
                ));
            }
            HomePromotionFate::Settling | HomePromotionFate::NotCommitted => {
                return Err(BranchDenial::PromotionSettled);
            }
        }
        let (target, source) = self.promoted_heads(&entry, fork_branch, into, expected)?;
        // A promotion reverted on the target leaves the fork's head in its
        // history: promoting it again would look current and keep it out.
        self.refuse_undone_merge(&target, &source)?;
        // Every change of the fork is admitted again under the promoter's live
        // authority before anything is recorded: the merge ability, or reach
        // over each record the fork touched.
        let authority = self.merge_authority(&target, &source)?;
        self.import(&entry, (&target, &source), &authority)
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
    /// operation's principal, and record where it landed. One that certainly
    /// did not land leaves the key allocated.
    fn import(
        &self,
        entry: &HomePromotionEntry,
        (target, source): (&ProductBranchObservation, &ProductBranchObservation),
        authority: &MergeAuthority,
    ) -> Result<LandedDraft, BranchDenial> {
        let key = entry.key;
        let draft = [entry.intent.fork_commit.to_le_bytes(), *b"promote\0"];
        let admitted = self.decide_merge(target, draft.as_flattened(), authority)?;
        let promoter = self.custody_principal();
        self.custody()
            .begin_promotion(self.execution, key, promoter)?;
        let resolutions = WorthQueryMergeResolutions::default();
        let principal = self.session.call_principal();
        let families = self.coupled_families();
        let coupling = WorthQuerySettlementCouplingContext {
            principal: &principal,
            families: &families,
        };
        let merged = merge_branch(
            self.graph,
            self.phase,
            self.scope(),
            &P::merge_policies(),
            (target, source, &resolutions),
            &admitted,
            Some(&coupling),
        )
        .map(|settlement| self.after_settlement(settlement));
        match merged {
            Ok(WorthQueryMergeOutcome::Merged {
                revision,
                merged,
                recomputed,
            }) => {
                let revision = ProductRevision(revision);
                self.land_promotion(entry, revision)?;
                let derived =
                    Owed::Drafted(remaining_derived(merged.derived_outputs(), &recomputed));
                let recomputed = RecomputedOutputs::from_settled(revision, &recomputed);
                Ok(self.landed(target_branch(target), revision, derived, recomputed))
            }
            // The target holds the fork already: the promotion settles where it is.
            Ok(WorthQueryMergeOutcome::AlreadyCurrent) => {
                let revision = ProductRevision(target.reference_generation().get());
                self.land_promotion(entry, revision)?;
                Ok(self.landed(
                    target_branch(target),
                    revision,
                    Owed::Drafted(Vec::new()),
                    RecomputedOutputs::default(),
                ))
            }
            Ok(WorthQueryMergeOutcome::Conflicted(_)) => {
                self.custody().release_promotion(self.execution, key)?;
                Err(BranchDenial::ConflictsRemain)
            }
            // Whether it published is the target's to tell: recovery reads it.
            Err(denial) if denial.denial_class() == DenialClass::Indeterminate => {
                Err(BranchDenial::Merge(denial))
            }
            Err(denial) => {
                self.custody().release_promotion(self.execution, key)?;
                Err(BranchDenial::Merge(denial))
            }
        }
    }

    /// Record where a promotion landed. The record names the commit, so what
    /// made it is recorded with it, in one record.
    pub(in crate::application_home::branch_catalog) fn land_promotion(
        &self,
        entry: &HomePromotionEntry,
        revision: ProductRevision,
    ) -> Result<(), BranchDenial> {
        let commit = self.commit_at(entry.intent.target_branch, revision)?;
        let landing = (revision.get(), commit.ordinal());
        Ok(self
            .custody()
            .land_promotion(self.execution, entry.key, landing)?)
    }
}

/// The branch whose head `target` is.
fn target_branch(target: &ProductBranchObservation) -> WorthQueryProductBranch {
    home_product_branch(target.lifecycle_incarnation())
}
