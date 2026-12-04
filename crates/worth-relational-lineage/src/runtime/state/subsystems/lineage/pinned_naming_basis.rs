//! A detached naming basis for a Native reader that already admitted a snapshot.
use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::lineage::groups::{BranchGroupState, GroupStateAt, GroupStateDenial};
use crate::lineage::index::{PersistentNameBranchIndex, PersistentNameIndexDenial};
use crate::lineage::tiered::PinnedNamingStore;

use super::branch_tables::BranchTable;
use super::name_indexes::BranchNameIndex;
use super::LineageSubsystem;

/// The selected branch's copy-on-write naming roots and the cold directories
/// those roots name. The serving index can advance its floor independently.
#[derive(Debug)]
pub struct PinnedBranchNamingBasis {
    index: Option<BranchNameIndex>,
    groups: Result<BranchGroupState, GroupStateDenial>,
    _index_store: Option<PinnedNamingStore>,
    _group_store: Option<PinnedNamingStore>,
}

impl LineageSubsystem {
    /// Share only the branch read by this pin, including each component's
    /// actual cold source. The naming lock serializes capture with checkpoint
    /// swaps and retention-floor changes.
    pub fn pin_branch_naming(
        &self,
        branch: &BranchId,
        commit: CommitId,
    ) -> PinnedBranchNamingBasis {
        let state = self.state.read();
        let index = state
            .name_indexes
            .by_branch
            .get(branch)
            .map(BranchTable::separate);
        let groups = state.group_state_at(branch, commit).map(|at| match at {
            GroupStateAt::Head(groups) => groups.fork(groups.base().cloned()),
            GroupStateAt::Past(groups) => groups,
        });
        let index_store = match &index {
            Some(BranchNameIndex::Current(index)) => {
                index.base().and_then(|base| base.source().store())
            }
            _ => None,
        };
        let group_store = groups
            .as_ref()
            .ok()
            .and_then(BranchGroupState::base)
            .and_then(|base| base.source().store());
        PinnedBranchNamingBasis {
            index,
            groups,
            _index_store: index_store,
            _group_store: group_store,
        }
    }
}

impl PinnedBranchNamingBasis {
    pub fn name_index(
        &self,
    ) -> Result<Option<&PersistentNameBranchIndex>, &PersistentNameIndexDenial> {
        match &self.index {
            None => Ok(None),
            Some(BranchNameIndex::Current(index)) => Ok(Some(index)),
            Some(BranchNameIndex::Unavailable(denial)) => Err(denial),
        }
    }

    pub fn group_state(&self) -> Result<&BranchGroupState, &GroupStateDenial> {
        self.groups.as_ref()
    }
}
