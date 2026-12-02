//! A review's draft, made again from the heads its Home pinned.
//!
//! A draft is made only while both branches are still at those heads: once
//! either moves, the review is of a merge nobody can make any more, and it is
//! proposed and reviewed again against the new heads.
//!
//! Nothing of a draft is stored but its heads and the sides chosen for its
//! conflicts: the draft is the same every time it is made from them, so the
//! packet a reviewer saw and the merge that settles are one.

use worth_query_execution::facade::application_home_integration::{
    home_product_branch, preview_resolved_merge,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryConflictSubject, WorthQueryMergeConflict, WorthQueryMergePreview,
    WorthQueryMergeResolutions, WorthQueryNamingResolutionPosture, WorthQueryPreviewOutcome,
    WorthQueryResolvedSide, WorthQueryReviewHeads, WorthQueryReviewPacket,
};
use worth_runtime_world::facade::ProductBranchObservation;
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
    /// The unresolved draft's conflicts, in canonical order. Their indices are
    /// what a resolution names.
    pub(super) conflicts: Vec<WorthQueryMergeConflict>,
    pub(super) resolutions: WorthQueryMergeResolutions,
    pub(super) resolved: WorthQueryMergePreview,
}

impl ReviewDraft {
    /// The first conflict that remains: an unresolved one by its index, or one
    /// only the resolved draft shows, such as a broken rule, past them.
    pub(super) fn next_unresolved(
        &self,
        entry: &HomeReviewEntry,
    ) -> Option<(u32, &WorthQueryMergeConflict)> {
        let unresolved = (0..entry.opening.conflicts)
            .find(|index| !entry.resolutions.contains_key(index))
            .and_then(|index| Some((index, self.conflicts.get(index as usize)?)));
        unresolved.or_else(|| {
            let index = entry.opening.conflicts;
            self.resolved
                .conflicts()
                .first()
                .map(|conflict| (index, conflict))
        })
    }

    /// The packet the sealed draft is reviewed as. None while a conflict remains.
    pub(super) fn packet(
        &self,
        entry: &HomeReviewEntry,
        heads: &PinnedHeads,
    ) -> Option<WorthQueryReviewPacket> {
        let resolved = resolved_sides(entry).ok()?;
        WorthQueryReviewPacket::seal(
            review_heads(&entry.opening, heads),
            &self.resolved,
            resolved,
        )
    }
}

pub(super) fn review_heads(
    opening: &HomeReviewOpening,
    heads: &PinnedHeads,
) -> WorthQueryReviewHeads {
    WorthQueryReviewHeads {
        target_branch: opening.target_branch,
        target_revision: opening.target_revision,
        target_head: *heads.target.selected_commit(),
        source_branch: opening.source_branch,
        source_head: *heads.source.selected_commit(),
    }
}

fn resolved_sides(
    entry: &HomeReviewEntry,
) -> Result<Vec<(u32, WorthQueryResolvedSide)>, BranchDenial> {
    entry
        .resolutions
        .iter()
        .map(|(index, code)| {
            let side =
                WorthQueryResolvedSide::of_code(*code).ok_or(BranchDenial::ReviewUnreadable)?;
            Ok((*index, side))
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
        if target.selected_commit().ordinal() != opening.target_commit {
            let current = ProductRevision(target.reference_generation().get());
            return Err(BranchDenial::ReviewedTargetMoved { current });
        }
        let source = head(opening.source_branch)?;
        if source.selected_commit().ordinal() != opening.source_commit {
            return Err(BranchDenial::SourceMoved);
        }
        Ok(PinnedHeads { target, source })
    }

    /// The review's draft, unresolved and with the sides chosen so far.
    pub(super) fn review_draft(
        &self,
        entry: &HomeReviewEntry,
        heads: &PinnedHeads,
    ) -> Result<ReviewDraft, BranchDenial> {
        let sides = resolved_sides(entry)?;
        self.sided_draft(heads, entry.opening.conflicts, &sides)
    }

    /// The draft of merging `heads`, which conflicts `conflicts` times before any
    /// side is chosen, with `sides` chosen.
    pub(super) fn sided_draft(
        &self,
        heads: &PinnedHeads,
        conflicts: u32,
        sides: &[(u32, WorthQueryResolvedSide)],
    ) -> Result<ReviewDraft, BranchDenial> {
        let preview = |resolutions| {
            let outcome = preview_resolved_merge(
                self.graph,
                self.phase,
                &P::merge_policies(),
                (&heads.target, &heads.source),
                resolutions,
            );
            match outcome.map_err(BranchDenial::Merge)? {
                WorthQueryPreviewOutcome::Preview(preview) => Ok(preview),
                // A review is opened only of a merge that changes something.
                WorthQueryPreviewOutcome::AlreadyCurrent => Err(BranchDenial::ReviewUnreadable),
            }
        };
        let none = WorthQueryMergeResolutions::default();
        let unresolved = preview(&none)?;
        let found = conflicts as usize;
        let conflicts = unresolved.conflicts().to_vec();
        if conflicts.len() != found {
            return Err(BranchDenial::ReviewUnreadable);
        }
        let mut resolutions = WorthQueryMergeResolutions::default();
        for (index, side) in sides {
            let (index, side) = (*index, *side);
            let conflict = conflicts
                .get(index as usize)
                .ok_or(BranchDenial::ReviewUnreadable)?;
            match conflict.subject() {
                WorthQueryConflictSubject::Naming { .. } => resolutions
                    .resolve_naming(conflict, WorthQueryNamingResolutionPosture::from_side(side)),
                _ => resolutions.resolve(conflict, side),
            }
            .map_err(|_| BranchDenial::ConflictNotResolvable)?;
        }
        let resolved = match resolutions.is_empty() {
            true => unresolved,
            false => preview(&resolutions)?,
        };
        Ok(ReviewDraft {
            conflicts,
            resolutions,
            resolved,
        })
    }
}
