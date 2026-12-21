//! The read-only front door for immutable checkpoints.
use crate::{
    BranchId, CommitId, CommitRecord, Error, IsolatedHome, PinnedSnapshot, PrincipalId, MAIN,
};
use worth_query_decl::{Declares, Entity, EntityRef, Record, WorthEntity, WorthRecord};
use worth_relational::Reader;
use worth_value::Value;

impl<P> IsolatedHome<P> {
    /// Inspect MAIN as the caller identified by a trusted key, such as the
    /// key supplied to initial_owner. The application authenticates the caller.
    /// Only a successful pin exposes its principal, never directory standing.
    pub fn inspect_named(&self, key: &[u8]) -> Result<PinnedSnapshot<P>, Error> {
        match self.inspect(self.home.core.lowered.schema.principal_named(key)) {
            // MissingRight would include the principal the caller is looking up.
            Err(Error::Authz(_)) => Err(Error::ReleaseUnavailable),
            result => result,
        }
    }

    /// Named branches this principal may enter, in name order.
    pub fn list_branches(
        &self,
        principal: PrincipalId,
        prefix: &str,
    ) -> Result<Vec<(String, BranchId)>, Error> {
        self.home.session(principal)?.branches().list(prefix)
    }

    /// A hidden name answers exactly like a missing name.
    pub fn lookup_branch(&self, principal: PrincipalId, name: &str) -> Result<BranchId, Error> {
        self.home.session(principal)?.branches().lookup(name)
    }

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

    /// Durable keyed records use the same branch disclosure as a MAIN
    /// session.
    pub fn inspect_record<R: WorthRecord>(
        &self,
        principal: PrincipalId,
        key: &[Value],
    ) -> Result<Option<crate::DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        self.home.session(principal)?.record(key)
    }

    /// Whether `digest` is spent in nonce space `space` at the restored
    /// point, with every later spend the restore applied.
    pub fn inspect_nonce_spent(
        &self,
        principal: PrincipalId,
        space: &str,
        digest: &[u8],
    ) -> Result<bool, Error> {
        self.home.session(principal)?.is_nonce_spent(space, digest)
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
