//! The read-only front door for immutable checkpoints.
use crate::{
    BranchId, CommitId, CommitRecord, Error, IsolatedHome, PinnedSnapshot, PrincipalId, MAIN,
};
use worth_query_decl::{Declares, Entity, EntityRef, WorthEntity};
use worth_relational::Reader;

impl<P> IsolatedHome<P> {
    pub fn inspect(&self, principal: PrincipalId) -> Result<PinnedSnapshot<P>, Error> {
        self.inspect_branch(principal, MAIN)
    }

    pub fn inspect_branch(
        &self,
        principal: PrincipalId,
        branch: BranchId,
    ) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::head(&self.home.core, branch, Reader::new(principal))
    }

    pub fn inspect_at(
        &self,
        principal: PrincipalId,
        branch: BranchId,
        commit: CommitId,
    ) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::at(&self.home.core, branch, Reader::new(principal), commit)
    }

    /// Shared Home rows use the same branch disclosure as a MAIN session.
    pub fn inspect_home_row<E: WorthEntity>(
        &self,
        principal: PrincipalId,
        id: EntityRef<E>,
    ) -> Result<crate::DisclosedEntity<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.home.session(principal)?.home_row(id)
    }
}

impl<P> PinnedSnapshot<P> {
    /// The disclosed account of this commit, if the front door landed it.
    pub fn commit_info(&self) -> Result<Option<CommitRecord>, Error> {
        self.pinned()
            .read(|view| Ok(view.commit_meta()?.map(CommitRecord::of)))
    }

    pub fn tag(&self, slot: u32) -> Result<Option<CommitId>, Error> {
        self.pinned().read(|view| Ok(view.branch_tag(slot)?))
    }
}
