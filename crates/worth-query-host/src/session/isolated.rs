//! The read-only front door for immutable checkpoints.
use crate::{
    Ability, BranchId, BranchIntent, CommitId, CommitLogPage, CommitRecord, Divergence, Error,
    GrantTarget, IsolatedHome, MergeReview, PinnedSnapshot, PrincipalId, Unknown, MAIN,
};
use worth_query_decl::{Declares, Entity, EntityRef, Record, WorthEntity, WorthRecord};
use worth_relational::Reader;
use worth_value::Value;

// A durable revocation or deletion can refuse the snapshot before the
// ordinary branch check runs. Neither refusal may identify a hidden ID.
fn concealed(error: Error) -> Error {
    if matches!(error, Error::Authz(_)) || Unknown::Commit.says(&error) {
        Error::ReleaseUnavailable
    } else {
        error
    }
}

impl<P> IsolatedHome<P> {
    /// Inspect MAIN as the caller identified by a trusted key, such as the
    /// key supplied to initial_owner. The application authenticates the caller.
    /// Only a successful pin exposes its principal, never directory standing.
    pub fn inspect_named(&self, key: &[u8]) -> Result<PinnedSnapshot<P>, Error> {
        self.inspect(self.home.core.lowered.schema.principal_named(key))
    }

    /// Probe as a purpose-free [session](crate::Session::can) without opening one.
    /// Rows and scopes use `branch`. A branch target names its own branch.
    /// Hidden, absent and withheld targets answer false. A positive answer
    /// grants no authority to act.
    ///
    /// Closing consumes the isolated handle.
    /// ```compile_fail,E0382
    /// use worth_query_host::{Ability, GrantTarget, IsolatedHome, PrincipalId, MAIN};
    /// fn closed<P: worth_query_decl::WorthProgram>(home: IsolatedHome<P>, who: PrincipalId) {
    ///     home.close().unwrap();
    ///     let _ = home.can(who, MAIN, Ability::Enter, GrantTarget::Branch(MAIN));
    /// }
    /// ```
    pub fn can(
        &self,
        principal: PrincipalId,
        branch: BranchId,
        ability: Ability,
        target: GrantTarget,
    ) -> Result<bool, Error> {
        match self
            .home
            .core
            .may(Reader::new(principal), || Ok(branch), ability, target)
        {
            Err(Error::ReleaseUnavailable) => Ok(false),
            answer => answer,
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
        PinnedSnapshot::head(&self.home.core, branch, Reader::new(principal)).map_err(concealed)
    }

    pub fn inspect_at(
        &self,
        principal: PrincipalId,
        branch: BranchId,
        commit: CommitId,
    ) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::at(&self.home.core, branch, Reader::new(principal), commit)
            .map_err(concealed)
    }

    /// A page of first-parent commits, newest first. Pass the previous
    /// page's next cursor as `after`. No access to MAIN is needed.
    pub fn history(
        &self,
        principal: PrincipalId,
        branch: BranchId,
        after: Option<CommitId>,
        limit: usize,
    ) -> Result<CommitLogPage, Error> {
        let core = &self.home.core;
        core.require_open()?;
        let fenced = core
            .open_view(branch, Reader::new(principal), None)
            .map_err(concealed)?;
        core.release_through(&fenced.view, || {
            super::log::page(&fenced.view, after, limit)
        })
        .map_err(concealed)
    }

    /// Merge bases and ahead/behind counts, requiring entry on both branches.
    pub fn branch_divergence(
        &self,
        principal: PrincipalId,
        branch: BranchId,
        other: BranchId,
    ) -> Result<Divergence, Error> {
        super::merges::divergence(&self.home.core, Reader::new(principal), branch, other)
            .map_err(concealed)
    }

    /// Inspect this caller's saved choices under current disclosure. A
    /// changed head or different branch intent invalidates the draft
    /// just as it does on resume.
    pub fn inspect_saved_review(
        &self,
        principal: PrincipalId,
        target: BranchId,
        source: BranchId,
        intent: &BranchIntent,
    ) -> Result<Option<MergeReview<P>>, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        super::merges::saved_review(
            &self.home.core,
            Reader::new(principal),
            target,
            source,
            intent,
        )
        .map_err(concealed)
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
    #[inline]
    pub fn commit_info(&self) -> Result<Option<CommitRecord>, Error> {
        self.inner.commit_info()
    }

    #[inline]
    pub fn tag(&self, slot: u32) -> Result<Option<CommitId>, Error> {
        self.inner.tag(slot)
    }
}

impl crate::read::PinnedCore {
    fn commit_info(&self) -> Result<Option<CommitRecord>, Error> {
        self.pinned()?
            .read(|view| Ok(view.commit_meta()?.map(CommitRecord::of)))
    }

    fn tag(&self, slot: u32) -> Result<Option<CommitId>, Error> {
        self.pinned()?.read(|view| Ok(view.branch_tag(slot)?))
    }
}
