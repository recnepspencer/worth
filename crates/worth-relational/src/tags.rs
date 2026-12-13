//! Tag frontiers. A branch tag occupies a distinct slot in the same
//! home tag cluster. A commit outside the branch history is absent for
//! both observation and comparison, even if a rewind left a tag there.

use worth_authz::Ability;
use worth_id::{BranchId, CommitId, EntityId, TableId};

use crate::commit::DbRoot;

use crate::rows::{RowKey, SystemCluster, TagRow, PRESENCE};
use crate::view::ReadView;
use crate::Error;

pub fn tag_key(tag: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Tags, tag, PRESENCE)
}

pub fn tagged(root: &DbRoot, tag: EntityId) -> Result<Option<CommitId>, Error> {
    root.home_rows
        .get(&tag_key(tag))?
        .map(|row| TagRow::decode(row.cell()).map(|TagRow { commit }| commit))
        .transpose()
}

pub fn branch_slot(branch: BranchId, slot: u32) -> EntityId {
    EntityId::new(TableId::new(0), branch.get(), slot)
}

pub fn visible_tag(
    root: &DbRoot,
    branch: BranchId,
    tag: EntityId,
) -> Result<Option<CommitId>, Error> {
    let Some(id) = tagged(root, tag)? else {
        return Ok(None);
    };
    match root.branch_commit(branch, id) {
        Ok(_) => Ok(Some(id)),
        Err(Error::UnknownCommit(_)) => Ok(None),
        Err(other) => Err(other),
    }
}

impl ReadView {
    /// The branch's tag as of this root, only while its target belongs
    /// to the history this reader can pin here.
    pub fn branch_tag(&self, slot: u32) -> Result<Option<CommitId>, Error> {
        self.require_on_branch(Ability::Enter)?;
        visible_tag(&self.root, self.branch, branch_slot(self.branch, slot))
    }
}
