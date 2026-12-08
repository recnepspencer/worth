//! One non-cloneable Home wrapper owns the concrete lifecycle and Query service.
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_execution::facade::{
    application_installation::WorthQueryProgramApplicationRuntime,
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime, product::WorthQueryProductBranch,
};

pub(super) type DirectoryHome =
    worth_store_application::WorldReadmittedApplicationHome<(), (), (), (), ()>;

/// Startup-only trait-object boundary keeping rustdoc auto-trait synthesis on
/// `&WorthQueryApplicationHome` (e.g. `WorthQueryHostSession`) from walking
/// `worth-store-application`'s internal `im::Vector` index types past recursion
/// limit 128, while preserving the exact `Send + Sync + Unpin` contract and
/// drop order of `DirectoryHome`.
trait DirectoryHomeBacking: Send + Sync {
    fn as_home(&self) -> &DirectoryHome;
    fn into_home(self: Box<Self>) -> DirectoryHome;
}

impl DirectoryHomeBacking for DirectoryHome {
    fn as_home(&self) -> &DirectoryHome {
        self
    }

    fn into_home(self: Box<Self>) -> DirectoryHome {
        *self
    }
}

pub(super) struct ErasedDirectoryHome(Box<dyn DirectoryHomeBacking>);

impl ErasedDirectoryHome {
    pub(super) fn new(home: DirectoryHome) -> Self {
        Self(Box::new(home))
    }

    pub(super) fn into_inner(self) -> DirectoryHome {
        self.0.into_home()
    }
}

impl Deref for ErasedDirectoryHome {
    type Target = DirectoryHome;

    fn deref(&self) -> &Self::Target {
        self.0.as_home()
    }
}

const _: fn() = || {
    fn assert_auto_traits<T: Send + Sync + Unpin>() {}
    assert_auto_traits::<ErasedDirectoryHome>();
};

/// Whether opening this Home initialized a brand-new Home or readmitted an
/// existing one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryHomeOpenDisposition {
    Created,
    Opened,
}

/// One Home. Owned sessions and gestures share its interior, so closing the
/// Home refuses while any of them still borrows it for a call.
pub struct WorthQueryApplicationHome<Schema, Program> {
    pub(super) inner: Arc<HomeInner<Schema, Program>>,
}

/// The Home's custody, shared with the owned handles it issued. Closing
/// requires the only strong reference.
pub struct HomeInner<Schema, Program> {
    pub(super) query: WorthQueryProgramApplicationRuntime<Schema, Program>,
    pub(crate) global: Option<
        Arc<
            worth_query_execution::facade::application_installation::GlobalQueryApplication<Schema>,
        >,
    >,
    pub(super) directory: Option<ErasedDirectoryHome>,
    /// The filesystem directory of a Directory Home, recorded once it opens.
    pub(super) directory_path: OnceLock<std::path::PathBuf>,
    pub(super) checkpoint_limits: worth_store_application::ApplicationHomeCheckpointLimits,
    pub(super) open_disposition: WorthQueryHomeOpenDisposition,
    pub(crate) scope_access_sequence: Mutex<crate::shared_access::ScopeAccessSequence>,
    pub(crate) auto_key_claims: Arc<crate::session::auto_key::AutoKeyClaims>,
    /// Coordinates Home writeback and branch lifecycle with root adoption.
    pub(super) root_change: Mutex<()>,
    /// Owned sessions and live subscriptions this Home must release on close.
    pub(crate) owned: std::sync::Arc<super::owned_holds::OwnedRuntimeHolds>,
    pub(crate) attachment: HomeAttachment<Schema, Program>,
    /// Commit callbacks of this Home and their notifier.
    pub(crate) commit_watch: std::sync::Arc<crate::background::commit_watch::CommitWatchRegistry>,
    /// Operator transaction taps of this Home and their notifier.
    pub(crate) transaction_taps:
        std::sync::Arc<crate::application_home::diagnostics::TransactionTapRegistry>,
    /// The forks of this Home, which govern its branches.
    pub(crate) environments:
        std::sync::Arc<crate::application_home::environment_fork::EnvironmentForks>,
    /// Shared Home-owned durable retained-basis cursor store (Directory Homes).
    pub(super) durable_historical_bases:
        OnceLock<worth_store_application::DurableHistoricalBasisStore>,
    /// Shared Home-owned memory retained-basis cursor store (Memory Homes).
    pub(super) memory_historical_bases:
        OnceLock<worth_store_application::MemoryHistoricalBasisStore>,
    pub(super) blob_staging_bytes: u64,
    pub(super) memory_blobs: OnceLock<worth_store_application::MemoryBlobStore>,
    /// Active ReaderLoan refcounts and deferred retirement for retained Query branches.
    pub(super) retained_branch_custody: Mutex<super::historical_cursor::RetainedBranchCustody>,
    /// The abilities its configuration governs this Home's branches by, in
    /// place of its program's. Fixed as the Home opens.
    pub(crate) branch_authorization: InstalledBranchAuthorization<Schema>,
    /// The abilities its configuration governs this Home's forks by, in place
    /// of its program's. Fixed as the Home opens.
    pub(crate) fork_authorization: InstalledForkAuthorization<Schema>,
}

/// Shared weak location of a serving Home, updated if close admission
/// temporarily takes and then reconstructs its interior.
pub(crate) struct HomeAttachment<Schema, Program>(Arc<Mutex<Weak<HomeInner<Schema, Program>>>>);

impl<S, P> Default for HomeAttachment<S, P> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<S, P> Clone for HomeAttachment<S, P> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<S, P> HomeAttachment<S, P> {
    pub(crate) fn attached(&self) -> Option<WorthQueryApplicationHome<S, P>> {
        self.loan().map(WorthQueryApplicationHome::lend)
    }

    pub(crate) fn loan(&self) -> Option<Arc<HomeInner<S, P>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade()
    }

    fn is_observed(&self) -> bool {
        Arc::strong_count(&self.0) > 1 || Arc::weak_count(&self.0) != 0
    }

    fn bind(&self, inner: &Arc<HomeInner<S, P>>) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(inner);
    }
}

/// The branch abilities a Home's configuration installed, if it installed any.
pub(crate) type InstalledBranchAuthorization<Schema> =
    Option<Arc<super::branch_catalog::BranchAuthorization<Schema>>>;

/// The fork abilities a Home's configuration installed, if it installed any.
pub(crate) type InstalledForkAuthorization<Schema> =
    Option<Arc<super::environment_fork::ForkAuthorization<Schema>>>;

/// Installed Home authorizations preserved across close-refusal resumption.
pub(crate) type InstalledHomeAuthorizations<Schema> = (
    InstalledBranchAuthorization<Schema>,
    InstalledForkAuthorization<Schema>,
);

/// What an opening Home serves with once its custody is admitted: checkpoint
/// limits, installed branch/fork abilities, and optional external transport.
pub(crate) struct HomeServing<'authoring, Schema> {
    pub(super) kms_provider: super::secret_custody::HomeKeyProvider,
    pub(crate) checkpoint_limits: worth_store_application::ApplicationHomeCheckpointLimits,
    pub(crate) branch_authorization: InstalledBranchAuthorization<Schema>,
    pub(crate) fork_authorization: InstalledForkAuthorization<Schema>,
    pub(super) global_initial_state:
        Option<super::home_config::GlobalInitialStateFn<'authoring, Schema>>,
    pub(crate) external_effect_transport: Option<
        Arc<dyn worth_query_execution::facade::primary_graph::WorthQueryExternalEffectTransport>,
    >,
}

impl<Schema, Program> Deref for WorthQueryApplicationHome<Schema, Program> {
    type Target = HomeInner<Schema, Program>;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    pub(super) fn from_inner(inner: HomeInner<Schema, Program>) -> Self {
        let custody = inner.environments.branch_custody().clone();
        crate::audit::emergency_elevation::attach(
            inner.query.runtime(),
            move |execution, audit| {
                use crate::application_home::{HomeBranchAudit, HomeCustodyPrincipal};

                custody
                    .record_audit(
                        execution,
                        HomeBranchAudit {
                            principal: HomeCustodyPrincipal::new(
                                audit.issuer.to_owned(),
                                audit.subject.to_owned(),
                            ),
                            operation: audit.operation().code().to_owned(),
                            branch: audit.branch.to_owned(),
                            revision: None,
                            refusal: audit.refusal.map(str::to_owned),
                        },
                    )
                    .is_ok()
            },
        );
        let inner = Arc::new(inner);
        if inner.attachment.is_observed() {
            inner.attachment.bind(&inner);
        }
        Self { inner }
    }

    /// Keep an admitted loan of this exact serving allocation through close preflight.
    pub(crate) fn retain_owned_loan(&self) -> Self {
        Self::lend(Arc::clone(&self.inner))
    }

    pub(crate) fn attach_owned(&self) -> HomeAttachment<Schema, Program> {
        self.attachment.bind(&self.inner);
        self.attachment.clone()
    }

    /// An internal port borrows the serving Home without issuing an owned handle.
    pub(super) fn internal_home_loan(&self) -> impl Fn() -> Option<Self> + use<Schema, Program> {
        self.attachment.bind(&self.inner);
        let source = Arc::downgrade(&self.attachment.0);
        move || HomeAttachment(source.upgrade()?).attached()
    }

    /// Before the Home lends calls, workflow installation owns its interior.
    pub(super) fn with_exclusive_inner<Input, Output>(
        &mut self,
        input: Input,
        act: impl FnOnce(&mut HomeInner<Schema, Program>, Input) -> Output,
    ) -> Result<Output, Input> {
        if Arc::strong_count(&self.attachment.0) != 1 {
            return Err(input);
        }
        *self
            .attachment
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Weak::new();
        let result = match Arc::get_mut(&mut self.inner) {
            Some(inner) => Ok(act(inner, input)),
            None => Err(input),
        };
        if self.attachment.is_observed() {
            self.attachment.bind(&self.inner);
        }
        result
    }

    /// A reference an owned handle keeps until its Home closes.
    pub(crate) fn share(&self) -> Arc<HomeInner<Schema, Program>> {
        Arc::clone(&self.inner)
    }

    /// Lend a shared interior as a Home for one owned-handle call. The lent
    /// value only borrows custody: closing still needs the only reference.
    pub(crate) fn lend(inner: Arc<HomeInner<Schema, Program>>) -> Self {
        Self { inner }
    }
}
impl<Schema, Program> WorthQueryApplicationHome<Schema, Program>
where
    Schema: worth_query_declaration::facade::application_schema::ApplicationSchemaComposition,
{
    /// Retain this installation's invariant projection for application command owners.
    /// Reopening retains the readmitted installation; no initializer is replayed.
    pub fn retain_invariant_projection_authority(
        &self,
    ) -> worth_query_execution::facade::primary_graph::WorthQueryApplicationProjectionAuthority<
        Schema,
    > {
        worth_query_execution::facade::application_home_integration::retain_home_invariant_projection(
            &self.query,
        )
    }
}
impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    pub fn runtime(&self) -> &WorthQueryProgramApplicationRuntime<Schema, Program> {
        &self.query
    }
    /// Transitional access for existing Bank and certification integrations.
    #[doc(hidden)]
    #[deprecated(note = "Tier 3 will remove raw graph access. Use Home and Session handles.")]
    pub fn primary_graph(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.graph_runtime()
    }

    pub(crate) fn graph_runtime(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.query.runtime()
    }
    /// The admission clock installed with this Home.
    pub fn clock(&self) -> &WorthQueryAdmissionClock
    where
        Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
    {
        self.graph_runtime().runtime_clock().admission_clock()
    }
    pub fn is_directory(&self) -> bool {
        self.directory.is_some()
    }
    /// The filesystem directory this Home opened from; `None` for a Memory Home.
    pub(crate) fn directory_path(&self) -> Option<&std::path::Path> {
        self.directory_path.get().map(std::path::PathBuf::as_path)
    }
    /// Set once, by the opening that produced this Directory Home.
    pub(super) fn record_directory_path(&self, path: std::path::PathBuf) {
        let _already_recorded = self.directory_path.set(path);
    }
    /// Reports whether this opening created a new Home or reopened an existing one.
    pub fn open_disposition(&self) -> WorthQueryHomeOpenDisposition {
        self.open_disposition
    }
    /// The branch currently targeted by `home.session(...)` and `home.fork_preview(...)`.
    pub fn active_branch(&self) -> WorthQueryProductBranch
    where
        Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
    {
        self.graph_runtime().current_world()
    }

    /// Serializes a root movement with Home writeback and branch lifecycle.
    pub(crate) fn lock_root_change(&self) -> std::sync::MutexGuard<'_, ()> {
        self.root_change
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn with_active_branch<R>(
        &self,
        action: impl FnOnce(WorthQueryProductBranch) -> R,
    ) -> R
    where
        Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
    {
        let _root_change = self
            .root_change
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        action(self.active_branch())
    }

    pub fn home_identity(&self) -> Option<worth_foundational::facade::HomeIdentity> {
        self.directory.as_deref().map(DirectoryHome::home_identity)
    }
    pub fn home_incarnation(&self) -> Option<worth_foundational::facade::HomeIncarnation> {
        self.directory.as_deref().map(DirectoryHome::incarnation)
    }
}
