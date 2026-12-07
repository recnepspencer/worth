//! A review's draft, made again from the heads its Home pinned.
//!
//! A draft is made only while both branches are still at those heads: once
//! either moves, the review is of a merge nobody can make any more, and it is
//! proposed and reviewed again against the new heads.
//!
//! The authored draft is rebuilt from its heads and recorded choices. A
//! materialized review also binds the separately verified candidate head.
//! Approval verifies both before it moves the target.

use worth_query_execution::facade::application_home_integration::{
    home_product_branch, preview_resolved_merge,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryMergeConflict, WorthQueryMergePreview, WorthQueryMergeResolutions,
    WorthQueryPreviewOutcome, WorthQueryRecordedResolution, WorthQueryReviewHeads,
    WorthQueryReviewPacket,
};
use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchObservation};
use worth_store_application::{HomeReviewEntry, HomeReviewOpening};

use super::super::decision::BranchOperation;
use super::super::{BranchDenial, ProductRevision};
use crate::program::InstallableProgram;

/// The heads of a review, observed again.
pub(super) struct PinnedHeads {
    pub(super) target: ProductBranchObservation,
    pub(super) source: ProductBranchObservation,
}

/// A review's draft before and after the sides chosen so far.
pub(super) struct ReviewDraft {
    pub(super) resolutions: WorthQueryMergeResolutions,
    pub(super) resolved: WorthQueryMergePreview,
}

impl ReviewDraft {
    /// The packet the sealed draft is reviewed as. None while a conflict remains.
    pub(super) fn packet(
        &self,
        entry: &HomeReviewEntry,
        heads: &PinnedHeads,
        candidate: Option<CompositeCommitIdentity>,
    ) -> Option<WorthQueryReviewPacket> {
        let resolved = recorded_choices(entry).ok()?;
        WorthQueryReviewPacket::seal(
            review_heads(&entry.opening, heads, candidate),
            &self.resolved,
            resolved,
        )
    }
}

pub(super) fn review_heads(
    opening: &HomeReviewOpening,
    heads: &PinnedHeads,
    review_branch_head: Option<CompositeCommitIdentity>,
) -> WorthQueryReviewHeads {
    WorthQueryReviewHeads {
        target_branch: opening.target_branch,
        target_revision: opening.target_revision,
        target_head: *heads.target.selected_commit(),
        source_branch: opening.source_branch,
        source_head: *heads.source.selected_commit(),
        review_branch_head,
    }
}

fn recorded_choices(
    entry: &HomeReviewEntry,
) -> Result<Vec<(u32, WorthQueryRecordedResolution)>, BranchDenial> {
    entry
        .resolutions
        .iter()
        .map(|(index, code)| {
            let choice = WorthQueryRecordedResolution::read(code.bytes())
                .ok_or(BranchDenial::ReviewUnreadable)?;
            Ok((*index, choice))
        })
        .collect()
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// The heads `entry` pinned, while both branches still hold them.
    pub(super) fn pinned_heads(
        &self,
        entry: &HomeReviewEntry,
    ) -> Result<PinnedHeads, BranchDenial> {
        let opening = &entry.opening;
        let head = |branch| self.observe(home_product_branch(self.occurrence_of(branch)?));
        let target = head(opening.target_branch)?;
        if target.selected_commit().ordinal() != opening.target_commit
            || target.reference_generation().get() != opening.target_revision
        {
            let current = ProductRevision(target.reference_generation().get());
            return Err(BranchDenial::ReviewedTargetMoved { current });
        }
        let source = head(opening.source_branch)?;
        if source.selected_commit().ordinal() != opening.source_commit
            || source.reference_generation().get() != opening.source_revision
        {
            return Err(BranchDenial::SourceMoved);
        }
        Ok(PinnedHeads { target, source })
    }

    pub(super) fn next_review_conflict(
        &self,
        entry: &HomeReviewEntry,
        heads: &PinnedHeads,
    ) -> Result<Option<(u32, WorthQueryMergeConflict)>, BranchDenial> {
        let Some(index) =
            (0..entry.opening.conflicts).find(|index| !entry.resolutions.contains_key(index))
        else {
            return Ok(None);
        };
        let preview = self.preview_choices(heads, &WorthQueryMergeResolutions::default())?;
        preview
            .conflicts()
            .get(index as usize)
            .cloned()
            .map(|conflict| Some((index, conflict)))
            .ok_or(BranchDenial::ReviewUnreadable)
    }

    fn preview_choices(
        &self,
        heads: &PinnedHeads,
        resolutions: &WorthQueryMergeResolutions,
    ) -> Result<WorthQueryMergePreview, BranchDenial> {
        match preview_resolved_merge(
            self.graph,
            self.phase,
            &P::merge_policies(),
            (&heads.target, &heads.source),
            resolutions,
        )
        .map_err(BranchDenial::Merge)?
        {
            WorthQueryPreviewOutcome::Preview(preview) => Ok(preview),
            WorthQueryPreviewOutcome::AlreadyCurrent => Err(BranchDenial::ReviewUnreadable),
        }
    }

    /// The review's draft, unresolved and with the sides chosen so far.
    pub(super) fn review_draft(
        &self,
        entry: &HomeReviewEntry,
        heads: &PinnedHeads,
    ) -> Result<ReviewDraft, BranchDenial> {
        let sides = recorded_choices(entry)?;
        self.sided_draft(heads, entry.opening.conflicts, &sides)
    }

    /// The draft of merging `heads`, which conflicts `conflicts` times before any
    /// side is chosen, with `sides` chosen.
    pub(super) fn sided_draft(
        &self,
        heads: &PinnedHeads,
        conflicts: u32,
        sides: &[(u32, WorthQueryRecordedResolution)],
    ) -> Result<ReviewDraft, BranchDenial> {
        let unresolved = self.preview_choices(heads, &WorthQueryMergeResolutions::default())?;
        let found = conflicts as usize;
        let conflicts = unresolved.conflicts().to_vec();
        if conflicts.len() != found {
            return Err(BranchDenial::ReviewUnreadable);
        }
        let mut resolutions = WorthQueryMergeResolutions::default();
        for (index, recorded) in sides {
            let conflict = conflicts
                .get(*index as usize)
                .ok_or(BranchDenial::ReviewUnreadable)?;
            let choice = recorded.choice().ok_or(BranchDenial::ReviewUnreadable)?;
            resolutions
                .apply_choice(conflict, choice)
                .map_err(|_| BranchDenial::ConflictNotResolvable)?;
        }
        let resolved = match resolutions.is_empty() {
            true => unresolved,
            false => self.preview_choices(heads, &resolutions)?,
        };
        Ok(ReviewDraft {
            resolutions,
            resolved,
        })
    }
}
