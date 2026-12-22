//! A pinned group's total, fenced by a head opened for it alone.

use worth_home::ReleaseFence;
use worth_id::EntityId;

use super::{again, Fence, Pinned};
use crate::Error;

impl Pinned {
    /// Fence the entire observation, including errors, against a fresh head.
    /// The selected root is retained directly, without a history walk.
    pub(crate) fn group_total(
        &self,
        slot: usize,
        owner: EntityId,
        bucket: i64,
        index: &'static str,
    ) -> Result<(u64, i128), Error> {
        let stale = || Error::SnapshotStale {
            commit: self.origin.commit(),
        };
        if matches!(self.fence, Fence::Attempt) {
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
                match head.view.group_total(&self.origin, slot, owner, bucket) {
                    Err(worth_relational::Error::AggregateOverflow) => {
                        Err(Error::AggregateOverflow { index })
                    }
                    total => Ok(total?),
                }
            })
        })
    }
}
