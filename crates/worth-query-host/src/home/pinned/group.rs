//! A pinned group's total, fenced by a head opened for it alone.

use worth_home::ReleaseFence;
use worth_id::EntityId;

use super::{again, Fence, Pinned};
use crate::Error;

impl Pinned {
    /// Fence the entire observation, including errors, against a fresh head.
    /// The selected root is retained directly, without a history walk.
    pub(crate) fn reduction<S: worth_value::WorthSummary>(
        &self,
        slot: usize,
        owner: EntityId,
        key: &[worth_value::Value],
    ) -> Result<worth_value::Reduced<S>, Error> {
        let stale = || Error::SnapshotStale {
            commit: self.origin.commit(),
        };
        // A confined preview recipe is already part of settled release.
        // A published head would both miss the drafted members and
        // belong to a different access cache from this private view.
        if matches!(&self.fence, Fence::Confined(_))
            && matches!(
                self.scope(),
                worth_relational::AttemptScope::CommitPreview
                    | worth_relational::AttemptScope::MergePreview
            )
        {
            return Ok(self.origin.reduction(&self.origin, slot, owner, key)?);
        }
        if matches!(self.fence, Fence::Attempt(_)) {
            return Err(stale());
        }
        let open = || {
            self.core
                .try_open_view(self.origin.branch(), self.reader, None)?
                .ok_or_else(stale)
        };
        again(|| {
            let head = open()?;
            let fence = ReleaseFence::Head(&head.view);
            self.core.release_after(fence, None, || {
                Ok(head.view.reduction(&self.origin, slot, owner, key)?)
            })
        })
    }
}
