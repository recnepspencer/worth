//! Tag frontiers. A branch tag occupies a distinct slot in the same
//! home tag cluster. A commit outside the branch history is absent for
//! both observation and comparison, even if a rewind left a tag there.

use worth_authz::{Ability, Audience, BranchAuthorization, WriteRequest};
use worth_id::{BranchId, CommitId, EntityId, TableId};

use super::{Home, Receipt};
use crate::commit::{DbRoot, RootDelta};
use crate::constraints::Facts;
use crate::lifecycle::{admit, TagFrontierOp};
use crate::rows::{LoggedWrite, RowKey, SystemCluster, TagRow, PRESENCE};
use crate::view::{ReadView, Reader};
use crate::Error;

fn tag_key(tag: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Tags, tag, PRESENCE)
}

fn tagged(root: &DbRoot, tag: EntityId) -> Result<Option<CommitId>, Error> {
    root.home_rows
        .get(&tag_key(tag))?
        .map(|row| TagRow::decode(row.cell()).map(|TagRow { commit }| commit))
        .transpose()
}

fn branch_slot(branch: BranchId, slot: u32) -> EntityId {
    EntityId::new(TableId::new(0), branch.get(), slot)
}

fn visible(root: &DbRoot, branch: BranchId, tag: EntityId) -> Result<Option<CommitId>, Error> {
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
        visible(&self.root, self.branch, branch_slot(self.branch, slot))
    }
}

impl Home {
    pub fn tag(&self, tag: EntityId) -> Result<Option<CommitId>, Error> {
        tagged(&*self.root()?, tag)
    }

    /// Points `tag` at `commit` if it currently points at `expected`.
    pub fn tag_frontier_expected(
        &self,
        tag: EntityId,
        expected: Option<CommitId>,
        commit: CommitId,
    ) -> Result<Receipt, Error> {
        self.change_tag(tag, expected, Some(commit), None)
    }

    /// Changes one branch-local tag under the same fence that checks
    /// entry, direct-write authority and history membership.
    pub fn change_branch_tag(
        &self,
        branch: BranchId,
        reader: Reader,
        slot: u32,
        expected: Option<CommitId>,
        target: Option<CommitId>,
    ) -> Result<Receipt, Error> {
        self.change_tag(
            branch_slot(branch, slot),
            expected,
            target,
            Some((branch, reader)),
        )
    }

    fn change_tag(
        &self,
        tag: EntityId,
        expected: Option<CommitId>,
        target: Option<CommitId>,
        by: Option<(BranchId, Reader)>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<TagFrontierOp>(&self.shared.admission)?;
        self.moved(&pass, &[], |root| {
            let current = if let Some((branch, reader)) = by {
                self.admit_tag(root, branch, reader)?;
                if let Some(id) = target {
                    root.branch_commit(branch, id)?;
                }
                visible(root, branch, tag)?
            } else {
                if let Some(id) = target {
                    root.commit(id)?;
                }
                tagged(root, tag)?
            };
            if current != expected || (expected.is_none() && target.is_none()) {
                return Err(Error::TagMoved);
            }
            if let Some(commit) = target {
                super::blob_gc::Reachability::check_tag(root, commit, self.store().blobs())?;
            }
            let after = target.map(|commit| TagRow { commit }.cell());
            Ok(RootDelta::Home {
                writes: vec![LoggedWrite::authored(tag_key(tag), after)],
                effects: Vec::new(),
            })
        })
    }

    fn admit_tag(&self, root: &DbRoot, branch: BranchId, reader: Reader) -> Result<(), Error> {
        let head = root.head(branch)?;
        let facts = Facts::new(&root.home_rows, &head.snapshot.rows);
        let auth = BranchAuthorization::all_from(self.shared.schema.policy().clone());
        let now = self.now()?;
        let actor = Audience::new(reader.principal(), branch, now);
        let write = WriteRequest::new(actor, root.protection(branch)?, &[]);
        let admitted = auth
            .authorize_source_read(&facts, reader.on(branch, now), &[])
            .and_then(|()| auth.authorize_write(&facts, &write));
        facts.settle()?;
        admitted?;
        Ok(())
    }
}
