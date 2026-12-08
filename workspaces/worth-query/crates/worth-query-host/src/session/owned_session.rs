//! Owned `'static` sessions: a session that holds its Home's shared interior
//! through a serving attachment, so a desktop or GUI value can store the Home,
//! its session, its gestures and its owned live subscriptions side by side.
//! Each call lends the full Home (workspace, previews, branch comparison).
//! Closing the Home releases the session, after which every call refuses
//! `HomeClosed`.
use std::sync::{Arc, Mutex, OnceLock};

use crate::application_home::diagnostics::TransactionTapRegistry;
use crate::application_home::environment_fork::EnvironmentForks;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::{
    application_installation::WorthQueryProgramApplicationRuntime, product::WorthQueryCommitPulse,
};

use super::{SessionHome, SessionSettings, WorthQueryHostSession};
use crate::application_home::owned_holds::{OwnedRuntimeHold, OwnedRuntimeHolds};
use crate::application_home::runtime::HomeAttachment;
use crate::application_home::WorthQueryApplicationHome;
use crate::background::call_worker::CallWorker;
use crate::background::commit_watch::{
    CommitWatchRegistry, WorthQueryCommitWatchDenial, WorthQueryCommitWatchGuard,
    WorthQueryCommittedBasisVersion,
};

mod background_calls;
mod snapshot;
pub use snapshot::WorthQueryOwnedSessionSnapshot;
mod workspace;
pub use workspace::OwnedSessionWorkspace;

/// A call of an owned session refused, or its Home closed first.
#[derive(Debug)]
pub enum WorthQueryOwnedSessionDenial<Denial> {
    /// The Home closed and released this session; open a new Home and session.
    HomeClosed,
    Denied(Denial),
}

/// A session with no Home borrow, from [`WorthQueryHostSession::into_owned`].
///
/// Clones share an attachment to the serving Home. [`Self::with_session`] lends the
/// borrowed API. Use [`Self::try_with_session`] for a fallible operation.
/// A renewing session keeps renewing. Each unpinned call selects the
/// current serving branch.
pub struct WorthQueryOwnedSession<Schema: ApplicationSchema, Program> {
    custody: Arc<OwnedRuntime<Schema, Program>>,
    holds: Arc<OwnedRuntimeHolds>,
    commit_watch: Arc<CommitWatchRegistry>,
    transaction_taps: Arc<TransactionTapRegistry>,
    auto_key_claims: Arc<super::auto_key::AutoKeyClaims>,
    environments: Arc<EnvironmentForks>,
    branch_authorization:
        Option<Arc<crate::application_home::branch_catalog::BranchAuthorization<Schema>>>,
    fork_authorization:
        Option<Arc<crate::application_home::environment_fork::ForkAuthorization<Schema>>>,
    pulse: WorthQueryCommitPulse,
    settings: SessionSettings<Schema>,
}

/// The Home interior an owned session holds, `None` once its Home closed,
/// and the call worker its clones share, started by the first `spawn_*`.
pub(crate) struct OwnedRuntime<Schema, Program> {
    view: Mutex<Option<OwnedSessionView<Schema, Program>>>,
    fork: bool,
    calls: OnceLock<CallWorker>,
}

enum OwnedSessionView<Schema, Program> {
    Home(HomeAttachment<Schema, Program>),
    Fork {
        runtime: WorthQueryProgramApplicationRuntime<Schema, Program>,
        global: Option<
            Arc<
                worth_query_execution::facade::application_installation::GlobalQueryApplication<
                    Schema,
                >,
            >,
        >,
    },
}

impl<Schema, Program> OwnedRuntime<Schema, Program> {
    pub(super) const fn is_fork(&self) -> bool {
        self.fork
    }

    /// The Home to lend for one call, or `None` once it closed.
    pub(crate) fn attached(&self) -> Option<WorthQueryApplicationHome<Schema, Program>> {
        match self
            .view
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()?
        {
            OwnedSessionView::Home(home) => home.attached(),
            OwnedSessionView::Fork { .. } => None,
        }
    }
}

impl<Schema: 'static, Program: 'static> OwnedRuntimeHold for OwnedRuntime<Schema, Program> {
    fn release(&self) {
        drop(
            self.view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take(),
        );
    }
}

impl<Schema: ApplicationSchema, Program> Clone for WorthQueryOwnedSession<Schema, Program> {
    fn clone(&self) -> Self {
        Self {
            custody: Arc::clone(&self.custody),
            holds: Arc::clone(&self.holds),
            commit_watch: Arc::clone(&self.commit_watch),
            transaction_taps: Arc::clone(&self.transaction_taps),
            auto_key_claims: Arc::clone(&self.auto_key_claims),
            environments: Arc::clone(&self.environments),
            branch_authorization: self.branch_authorization.clone(),
            fork_authorization: self.fork_authorization.clone(),
            pulse: self.pulse.clone(),
            settings: self.settings.clone(),
        }
    }
}

impl<Schema, Program> WorthQueryHostSession<'_, Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// The same session (principal, renewal, branch, policy and limits) as an
    /// owned `'static` value that lends the Home during each call.
    pub fn into_owned(self) -> WorthQueryOwnedSession<Schema, Program> {
        let home = self.home.home();
        let view = match home {
            Some(home) => OwnedSessionView::Home(home.attach_owned()),
            None => OwnedSessionView::Fork {
                runtime: self.home.runtime().clone(),
                global: self.home.global().cloned(),
            },
        };
        let custody = Arc::new(OwnedRuntime {
            view: Mutex::new(Some(view)),
            fork: home.is_none(),
            calls: OnceLock::new(),
        });
        let hold: Arc<dyn OwnedRuntimeHold + Send + Sync> = custody.clone();
        self.home.holds().register_shared(Arc::downgrade(&hold));
        WorthQueryOwnedSession {
            custody,
            holds: Arc::clone(self.home.holds()),
            commit_watch: Arc::clone(self.home.commit_watch()),
            transaction_taps: Arc::clone(self.home.transaction_taps()),
            auto_key_claims: Arc::clone(self.home.auto_key_claims()),
            environments: Arc::clone(self.home.environments()),
            branch_authorization: self.home.installed_branch_authorization(),
            fork_authorization: self.home.installed_fork_authorization(),
            pulse: self.home.graph_runtime().product_runtime().commit_pulse(),
            settings: self.settings,
        }
    }
}

impl<Schema, Program> WorthQueryOwnedSession<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// [`WorthQueryHostSession::principal`]: the proof this session was
    /// created with. A renewing session acts under [`Self::current_principal`].
    pub const fn principal(&self) -> &WorthQueryAuthenticatedExternalPrincipal<Schema> {
        &self.settings.principal
    }

    /// [`WorthQueryHostSession::current_principal`]: the proof the next call
    /// acts under, renewed first when due.
    pub fn current_principal(&self) -> WorthQueryAuthenticatedExternalPrincipal<Schema> {
        self.settings.call_principal().into_owned()
    }

    /// [`WorthQueryApplicationHome::committed_basis_version`](crate::application_home::WorthQueryApplicationHome::committed_basis_version)
    /// of this session's Home. It stops changing once the Home closes.
    pub fn committed_basis_version(&self) -> WorthQueryCommittedBasisVersion {
        WorthQueryCommittedBasisVersion::of(&self.pulse)
    }

    /// [`WorthQueryApplicationHome::on_commit`](crate::application_home::WorthQueryApplicationHome::on_commit)
    /// for this session's Home; refuses `HomeClosed` once it closed.
    pub fn on_commit(
        &self,
        on_commit: impl Fn() + Send + Sync + 'static,
    ) -> Result<WorthQueryCommitWatchGuard, WorthQueryCommitWatchDenial> {
        if !self.is_attached() {
            return Err(WorthQueryCommitWatchDenial::HomeClosed);
        }
        self.commit_watch
            .watch(&self.holds, self.pulse.clone(), Arc::new(on_commit))
    }

    /// Whether the Home is still open for this session.
    pub fn is_attached(&self) -> bool {
        if self.custody.fork {
            return self
                .custody
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_some();
        }
        self.custody.attached().is_some()
    }

    pub(crate) fn custody(&self) -> &Arc<OwnedRuntime<Schema, Program>> {
        &self.custody
    }

    /// This session's settings for one call on `home`.
    pub(super) fn call_settings(
        &self,
        home: &WorthQueryApplicationHome<Schema, Program>,
    ) -> SessionSettings<Schema> {
        let mut settings = self.settings.clone();
        if settings.follows_workspace {
            settings.branch = home.active_branch();
        }
        settings
    }

    /// Names the next new commit, using the same options as a borrowed session.
    pub fn with_step_label(&self, label: impl Into<String>) -> Result<Self, super::UndoDenial> {
        let mut session = self.clone();
        session.settings.set_step_label(label.into())?;
        Ok(session)
    }

    /// Lends this session as a borrowed [`WorthQueryHostSession`] for one call.
    ///
    /// The call borrows the Home itself, so its workspace, previews and branch
    /// comparison behave as on a borrowed session. A Home retired from inside
    /// `body` refuses until `body` returns rather than blocking.
    pub fn with_session<R>(
        &self,
        body: impl FnOnce(&WorthQueryHostSession<'_, Schema, Program>) -> R,
    ) -> Result<R, WorthQueryOwnedSessionDenial<std::convert::Infallible>> {
        if self.custody.fork {
            let view = self
                .custody
                .view
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(OwnedSessionView::Fork { runtime, global }) = view.as_ref() else {
                return Err(WorthQueryOwnedSessionDenial::HomeClosed);
            };
            let runtime = runtime.clone();
            let global = global.clone();
            drop(view);
            return Ok(body(&WorthQueryHostSession {
                home: SessionHome::of_runtime(
                    &runtime,
                    global.as_ref(),
                    &self.holds,
                    &self.commit_watch,
                    &self.transaction_taps,
                    &self.auto_key_claims,
                    &self.environments,
                    self.branch_authorization.as_ref(),
                    self.fork_authorization.as_ref(),
                ),
                settings: self.settings.clone(),
            }));
        }
        let home = self
            .custody
            .attached()
            .ok_or(WorthQueryOwnedSessionDenial::HomeClosed)?;
        Ok(body(&WorthQueryHostSession {
            home: SessionHome::of_home(&home),
            settings: self.call_settings(&home),
        }))
    }

    /// Lends the borrowed API and preserves a typed operation refusal alongside
    /// the possibility that the Home has already closed.
    pub fn try_with_session<T, D>(
        &self,
        body: impl FnOnce(&WorthQueryHostSession<'_, Schema, Program>) -> Result<T, D>,
    ) -> Result<T, WorthQueryOwnedSessionDenial<D>> {
        match self.with_session(body) {
            Ok(outcome) => outcome.map_err(WorthQueryOwnedSessionDenial::Denied),
            Err(_) => Err(WorthQueryOwnedSessionDenial::HomeClosed),
        }
    }
}

worth_query_admission::query_denial_report!(
    impl [Denial: worth_execution::report::Reportable]
    WorthQueryOwnedSessionDenial<Denial>,
    "query.host.session.owned", "The owned session could not complete the call.",
    match {
        Self::HomeClosed => (NotFound),
        Self::Denied(cause) => (from cause),
    }
);
