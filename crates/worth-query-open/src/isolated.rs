//! Read-only inspection front door for immutable checkpoints and restored homes.

use std::sync::{Arc, OnceLock};

use worth_authz::{Ability, GrantTarget};
use worth_home::{BranchIntent, Divergence, PrefixReport};
use worth_id::{BranchId, CommitId, EntityId, HomeId};
use worth_query_decl::lowering::{
    Declares, Entity, ProgramScope, Record, WorthEntity, WorthRecord,
};
use worth_query_decl::{EntityRef, WorthProgram};
use worth_query_host::{
    ConflictReview, DisclosedEntity, Error, GovernanceTx, Home, PinnedSnapshot, MAIN,
};
use worth_query_runtime::{
    error_inner, CommitLogPage, Core, ErrorInner, RuntimeHome, RuntimeHomeReview,
    RuntimeSessionOps, Unknown,
};
use worth_relational::Reader;
use worth_store::RecoveryPoint;

/// Source facts at the selected point and the newly published destination.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RestoreReport {
    pub prefix: PrefixReport,
    pub destination: HomeId,
    pub destination_epoch: u32,
    pub release: [u8; 32],
}

impl RestoreReport {
    pub fn point(&self) -> RecoveryPoint {
        self.prefix.point
    }
}

fn concealed(error: Error) -> Error {
    if matches!(error_inner(&error), ErrorInner::Authz(_)) || Unknown::Commit.says(&error) {
        Error::release_unavailable()
    } else {
        error
    }
}

/// A read-only snapshot of a directory or a restored child. No session,
/// handler registry, secret, storage maintenance or driver capability.
///
/// ```compile_fail,E0599
/// fn mutate<P>(snapshot: worth_query_open::IsolatedHome<P>) {
///     snapshot.checkpoint();
/// }
/// ```
/// ```compile_fail,E0599
/// fn write<P>(snapshot: worth_query_open::IsolatedHome<P>, actor: worth_query_decl::EntityId) {
///     snapshot.session(actor);
/// }
/// ```
/// Branch mutations require the session branch handle.
/// ```compile_fail,E0599
/// fn branches<P>(snapshot: &worth_query_open::IsolatedHome<P>) {
///     snapshot.branches();
/// }
/// ```
pub struct IsolatedHome<P: ProgramScope> {
    home: Home<P>,
}

impl<P: WorthProgram> IsolatedHome<P> {
    pub(crate) fn new(core: Arc<Core>) -> Self {
        Self {
            home: <Home<P> as RuntimeHome<P>>::from_runtime(
                core,
                Arc::default(),
                Arc::new(OnceLock::new()),
            ),
        }
    }

    /// Trusted host access to the selected governance root, including
    /// keyed records. Only read methods exist on this attempt. As with
    /// [`Home::govern_read`], keep it out of principal-facing handlers.
    ///
    /// ```compile_fail,E0599
    /// use worth_query_decl::EntityId;
    /// use worth_query_host::Error;
    /// use worth_query_open::IsolatedHome;
    /// fn register<P: worth_query_decl::WorthProgram>(home: &IsolatedHome<P>) -> Result<EntityId, Error> {
    ///     home.govern_read(|g| g.set_principal(b"new", true))
    /// }
    /// ```
    /// ```compile_fail,E0599
    /// use worth_query_host::{Error, Grant};
    /// use worth_query_open::IsolatedHome;
    /// fn grant<P: worth_query_decl::WorthProgram>(home: &IsolatedHome<P>, grant: &Grant) -> Result<(), Error> {
    ///     home.govern_read(|g| g.grant(grant))
    /// }
    /// ```
    pub fn govern_read<R, E: From<Error>>(
        &self,
        read: impl FnOnce(&mut GovernanceTx<'_, P, false>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.home.govern_read(read)
    }

    pub fn close(self) -> Result<(), Error> {
        self.home.close()
    }

    /// This isolated home as `Q`, the program `P` is the public face of.
    #[inline]
    pub fn behind<Q: WorthProgram>(&self) -> Result<IsolatedHome<Q>, Error>
    where
        P: worth_query_decl::lowering::FaceOf<worth_query_decl::lowering::Behind<Q>>
            + ProgramScope<Resources = Q::Resources>,
    {
        Ok(IsolatedHome {
            home: self.home.behind::<Q>()?,
        })
    }
}

impl<P: ProgramScope> IsolatedHome<P> {
    fn core(&self) -> &Arc<Core> {
        <Home<P> as RuntimeHome<P>>::runtime_core(&self.home)
    }

    /// Inspect MAIN as the caller identified by a trusted key, such as the
    /// key supplied to `initial_owner`. The application authenticates the caller.
    /// Only a successful pin exposes its principal, never directory standing.
    pub fn inspect_named(&self, key: &[u8]) -> Result<PinnedSnapshot<P>, Error> {
        self.inspect(self.core().lowered.schema().principal_named(key))
    }

    /// Probe as a purpose-free session without opening one.
    /// Rows and scopes use `branch`. A branch target names its own branch.
    /// Hidden, absent and withheld targets answer false. A positive answer
    /// grants no authority to act.
    ///
    /// Closing consumes the isolated handle.
    /// ```compile_fail,E0382
    /// use worth_query_decl::{Ability, EntityId};
    /// use worth_query_host::{GrantTarget, MAIN};
    /// use worth_query_open::IsolatedHome;
    /// fn closed<P: worth_query_decl::WorthProgram>(home: IsolatedHome<P>, who: EntityId) {
    ///     home.close().unwrap();
    ///     let _ = home.can(who, MAIN, Ability::Enter, GrantTarget::Branch(MAIN));
    /// }
    /// ```
    pub fn can(
        &self,
        principal: EntityId,
        branch: BranchId,
        ability: Ability,
        target: GrantTarget,
    ) -> Result<bool, Error> {
        match self
            .core()
            .may(Reader::new(principal), || Ok(branch), ability, target)
        {
            Err(err) if matches!(error_inner(&err), ErrorInner::ReleaseUnavailable) => Ok(false),
            answer => answer,
        }
    }

    /// Named branches this principal may enter, in name order.
    pub fn list_branches(
        &self,
        principal: EntityId,
        prefix: &str,
    ) -> Result<Vec<(String, BranchId)>, Error> {
        self.home.session(principal)?.branches().list(prefix)
    }

    /// A hidden name answers exactly like a missing name.
    pub fn lookup_branch(&self, principal: EntityId, name: &str) -> Result<BranchId, Error> {
        self.home.session(principal)?.branches().lookup(name)
    }

    pub fn inspect(&self, principal: EntityId) -> Result<PinnedSnapshot<P>, Error> {
        self.inspect_branch(principal, MAIN)
    }

    pub fn inspect_branch(
        &self,
        principal: EntityId,
        branch: BranchId,
    ) -> Result<PinnedSnapshot<P>, Error> {
        <Home<P> as RuntimeHome<P>>::pin_head(self.core(), branch, Reader::new(principal))
            .map_err(concealed)
    }

    pub fn inspect_at(
        &self,
        principal: EntityId,
        branch: BranchId,
        commit: CommitId,
    ) -> Result<PinnedSnapshot<P>, Error> {
        <Home<P> as RuntimeHome<P>>::pin_at(self.core(), branch, Reader::new(principal), commit)
            .map_err(concealed)
    }

    /// A page of first-parent commits, newest first. Pass the previous
    /// page's next cursor as `after`. No access to MAIN is needed.
    pub fn history(
        &self,
        principal: EntityId,
        branch: BranchId,
        after: Option<CommitId>,
        limit: usize,
    ) -> Result<CommitLogPage, Error> {
        <Home<P> as RuntimeHome<P>>::history_page(
            self.core(),
            branch,
            Reader::new(principal),
            after,
            limit,
        )
        .map_err(concealed)
    }

    /// Merge bases and ahead/behind counts, requiring entry on both branches.
    pub fn branch_divergence(
        &self,
        principal: EntityId,
        branch: BranchId,
        other: BranchId,
    ) -> Result<Divergence, Error> {
        <Home<P> as RuntimeHome<P>>::branch_divergence(
            self.core(),
            Reader::new(principal),
            branch,
            other,
        )
        .map_err(concealed)
    }

    /// Inspect this caller's saved choices under current disclosure. A
    /// changed head or different branch intent invalidates the draft
    /// just as it does on resume.
    pub fn inspect_saved_review(
        &self,
        principal: EntityId,
        target: BranchId,
        source: BranchId,
        intent: &BranchIntent,
    ) -> Result<Option<ConflictReview<P>>, Error>
    where
        P: WorthProgram,
    {
        <Home<P> as RuntimeHomeReview<P>>::saved_review(
            self.core(),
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
        principal: EntityId,
        id: EntityRef<E>,
    ) -> Result<DisclosedEntity<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.home.session(principal)?.runtime_home_row(id)
    }

    /// Durable keyed records use the same branch disclosure as a MAIN
    /// session.
    pub fn inspect_record<R: WorthRecord>(
        &self,
        principal: EntityId,
        key: &R::Key,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        self.home.session(principal)?.runtime_record(key)
    }

    /// Whether `digest` is spent in nonce space `space` at the restored
    /// point, with every later spend the restore applied.
    pub fn inspect_nonce_spent(
        &self,
        principal: EntityId,
        space: &str,
        digest: &[u8],
    ) -> Result<bool, Error> {
        self.home
            .session(principal)?
            .runtime_is_nonce_spent(space, digest)
    }
}
