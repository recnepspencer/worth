//! What one side held and removed, as it was when it was removed.
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_runtime_world::facade::{RetainedCommitRange, RetainedRangeCommit};

use super::records::{EntityState, HistoricalRecords, RelationState};
use super::regions::{CommitTouches, TouchedRecords};
use super::WorthQueryBranchMergeDenial as Denial;

/// The commits one side made since each base.
#[derive(Clone, Copy)]
pub(super) struct SideHistory<'a, 'records> {
    pub(super) history: &'a HistoricalRecords<'records>,
    pub(super) ranges: &'a [RetainedCommitRange],
    pub(super) touches: &'a CommitTouches,
}

impl SideHistory<'_, '_> {
    /// The record as it was when a commit of this side removed it. A side that
    /// never held it did not, though it may have merged commits that touched it.
    pub(super) fn removed(&self, id: EntityId) -> Result<Option<EntityState>, Denial> {
        for commit in self.touching(|touched| touched.entities.contains(&id)) {
            if self.history.entity(commit.commit(), id)?.is_none()
                && let Some(held) = self.history.entity(commit.mainline(), id)?
            {
                return Ok(Some(held));
            }
        }
        Ok(None)
    }

    /// The relation as it was when a commit of this side removed it.
    pub(super) fn removed_relation(&self, id: RelationId) -> Result<Option<RelationState>, Denial> {
        for commit in self.touching(|touched| touched.relations.contains(&id)) {
            if self.history.relation(commit.commit(), id)?.is_none()
                && let Some(held) = self.history.relation(commit.mainline(), id)?
            {
                return Ok(Some(held));
            }
        }
        Ok(None)
    }

    fn touching(
        &self,
        touches: impl Fn(&TouchedRecords) -> bool,
    ) -> impl Iterator<Item = &RetainedRangeCommit> {
        self.ranges
            .iter()
            .flat_map(RetainedCommitRange::commits)
            .filter(move |commit| touches(self.touches.of(commit)))
    }
}
