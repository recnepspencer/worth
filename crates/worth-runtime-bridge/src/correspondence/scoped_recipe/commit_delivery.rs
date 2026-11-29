//! Match dependencies against the exact acknowledged publication lane.
use super::{BridgeScopedRecipe, BridgeScopedRecipeInvalidation};
use worth_relational::facade::{publication::PatchStreamPosition, transactions::CommitResult};
use worth_signal::facade::{ChangedRegion, SignalError};

impl BridgeScopedRecipe {
    /// Route this publication's scopes without taking a dirty snapshot of a
    /// newer publication. Duplicate or earlier positions require a full read
    /// by the receiver, since this lane cannot certify gap-free coverage.
    pub fn prepare_publication(
        &self,
        publication: &CommitResult,
        after: Option<PatchStreamPosition>,
        changes: impl IntoIterator<Item = ChangedRegion>,
        admit: impl FnMut(usize) -> Result<(), SignalError>,
    ) -> Result<Option<BridgeScopedRecipeInvalidation>, SignalError> {
        if self._registration.as_ref().is_none_or(|registration| {
            registration.branch() != &publication.envelope().commit.branch_id
        }) || after.is_some_and(|previous| publication.patch_position() <= previous)
        {
            return Ok(None);
        }
        self.prepare_admitted(changes, admit).map(Some)
    }
}
