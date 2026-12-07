//! Publish the candidate selected by the verified review packet.
use super::*;
use worth_query_execution::facade::application_home_integration::select_reviewed_merge;
use worth_runtime_world::facade::ProductBranchObservation;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    pub(super) fn settle_candidate_review(
        &self,
        entry: &HomeReviewEntry,
        (heads, draft, candidate): (&PinnedHeads, &ReviewDraft, &ProductBranchObservation),
        (key, expected): ([u8; 32], ProductRevision),
    ) -> Result<LandedDraft, BranchDenial> {
        let authority = self.review_merge_authority(
            &heads.target,
            &heads.source,
            !draft.resolutions.is_empty(),
        )?;
        let selected = candidate.selected_commit().ordinal().to_le_bytes();
        let admitted =
            self.decide_reviewed(&heads.target, (&selected, &entry.authors), &authority)?;
        self.custody().begin_settlement(
            self.execution,
            (entry.id, entry.revision),
            (key, expected.get()),
            self.custody_principal(),
        )?;
        let moved = select_reviewed_merge(
            self.graph,
            self.phase,
            (&heads.target, &heads.source, candidate),
            &admitted,
        );
        let moved = match moved {
            Ok(moved) => self.after_settlement(moved),
            Err(cause) => {
                if cause.denial_class() != DenialClass::Indeterminate {
                    self.custody().void_settlement(self.execution, entry.id)?;
                }
                return Err(BranchDenial::ReviewPublication(Box::new(cause)));
            }
        };
        let revision = ProductRevision(moved.reference_generation().get());
        let target = home_product_branch(moved.lifecycle_incarnation());
        self.settled_branch_write(BranchAuditOperation::ApproveMerge.code(), target, revision);
        self.land_review(entry, revision)?;
        Ok(self.landed(target, revision, RecomputedOutputs::default()))
    }
}
