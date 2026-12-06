//! A handle on one open fork.

use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;
use std::sync::Arc;
use worth_execution::ExecutionAllocationPolicy;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_admission::integration::impersonate_in_environment;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution::facade::{
    application_home_integration::{
        branch_obligations_open, home_branch_observation, home_product_branch,
        lock_branch_obligation_fence,
    },
    application_installation::{GlobalQueryApplication, WorthQueryProgramApplicationRuntime},
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    product::WorthQueryProductBranch,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestExt as _;
use worth_runtime_world::facade::LeaseState;
use worth_store_application::{
    HomeForkEntry, HomeForkId, HomeForkManifest, HomeForkRetention, HomeFrontierLoan,
};

use super::environments::EnvironmentForks;
use super::maintenance::ForkSettlement;
use super::typestate::{Promotable, Sandboxed};
use super::{AuthContext, ForkAbility, ForkAuthorization, ForkDenial, ForkPrincipalPolicy};
use crate::application_home::branch_catalog::BranchAuthorization;
use crate::application_home::diagnostics::TransactionTapRegistry;
use crate::application_home::owned_holds::EnvironmentForkCloseLease;
use crate::background::commit_watch::CommitWatchRegistry;
use crate::program::{InstallableProgram, Session};
use crate::session::{SessionHome, WorthQueryHostSession};

/// A linear handle on a fork of one program's Home.
///
/// The fork itself is durable: dropping the handle keeps it, and
/// `session.branches().open_fork(..)` returns another. An open handle keeps its
/// Home open. Close reports the fork share and returns the Home for retry.
///
/// Captured effects and the fork's clock exist only inside a sandbox.
///
/// ```
/// use worth_query_host::{facade::forks::{Fork, Sandboxed}, InstallableProgram, Session};
/// fn observe<P: InstallableProgram>(fork: &Fork<P, Sandboxed>, session: &Session<'_, P>) {
///     let _ = fork.captured_outbound(session);
///     let _ = fork.clock();
///     let _ = format!("{fork:?}");
/// }
/// ```
///
/// ```compile_fail,E0599
/// use worth_query_host::{facade::forks::{Fork, Live}, InstallableProgram, Session};
/// fn captured<P: InstallableProgram>(fork: &Fork<P, Live>, session: &Session<'_, P>) {
///     let _ = fork.captured_outbound(session);
/// }
/// ```
///
/// ```compile_fail,E0599
/// use worth_query_host::{facade::forks::{Fork, Live}, InstallableProgram};
/// fn clock<P: InstallableProgram>(fork: &Fork<P, Live>) {
///     let _ = fork.clock();
/// }
/// ```
///
/// ```compile_fail,E0599
/// use worth_query_host::{Home, InstallableProgram, Session};
/// fn captured<P: InstallableProgram>(home: &Home<P>, session: &Session<'_, P>) {
///     let _ = home.captured_outbound(session);
/// }
/// ```
///
/// A discarded fork is gone.
///
/// ```
/// use worth_query_host::{facade::forks::{AuthContext, Fork, Sandboxed}, InstallableProgram};
/// fn once<P: InstallableProgram>(fork: Fork<P, Sandboxed>, auth: &AuthContext<P::Schema>) {
///     let _ = fork.discard(auth);
/// }
/// ```
///
/// ```compile_fail,E0382
/// use worth_query_host::{facade::forks::{AuthContext, Fork, Sandboxed}, InstallableProgram};
/// fn twice<P: InstallableProgram>(fork: Fork<P, Sandboxed>, auth: &AuthContext<P::Schema>) {
///     let _ = fork.discard(auth);
///     let _ = fork.discard(auth);
/// }
/// ```
#[must_use = "dropping the handle keeps the fork; discard it to release it"]
pub struct Fork<P: InstallableProgram, Posture, Promotion = Promotable> {
    pub(super) runtime: WorthQueryProgramApplicationRuntime<P::Schema, P>,
    pub(super) global: Option<Arc<GlobalQueryApplication<P::Schema>>>,
    pub(super) custody: ForkCustody,
    /// The abilities its Home's configuration installed for its branches.
    pub(super) branch_authorization: Option<Arc<BranchAuthorization<P::Schema>>>,
    /// The abilities its Home's configuration installed for its forks.
    pub(super) fork_authorization: Option<Arc<ForkAuthorization<P::Schema>>>,
    kind: PhantomData<fn() -> (Posture, Promotion)>,
}

impl<P: InstallableProgram, Posture, Promotion> fmt::Debug for Fork<P, Posture, Promotion> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Fork").finish_non_exhaustive()
    }
}

/// A Session in a fork. While it lives, the fork's root stays readable whatever
/// happens to its lease. A Session cloned from it does not hold the lease.
pub struct ForkSession<'fork, P: InstallableProgram> {
    session: Session<'fork, P>,
    _loan: HomeFrontierLoan<'fork>,
}

impl<'fork, P: InstallableProgram> Deref for ForkSession<'fork, P> {
    type Target = Session<'fork, P>;

    fn deref(&self) -> &Self::Target {
        &self.session
    }
}

impl<P: InstallableProgram> ForkSession<'_, P> {
    /// Whether this session's fork still owns Query work that must settle there.
    pub fn has_open_obligations(&self) -> Result<bool, ForkDenial> {
        use crate::application_home::branch_catalog::{BranchAbility, BranchDenial};
        let principal = self.session.call_principal();
        if principal.is_expired() {
            return Err(ForkDenial::AuthenticationExpired);
        }
        let authorization = self
            .session
            .home
            .branch_authorization()
            .ok_or(ForkDenial::Origin(BranchDenial::AbilityNotDeclared(
                BranchAbility::ReadBranches,
            )))?;
        let scope = self.session.fresh_scope();
        let request = self.session.request_as(&principal, &scope);
        self.session.with_funded_advancement(&scope, |phase| {
            authorization
                .require(BranchAbility::ReadBranches, &request, &phase)
                .map_err(ForkDenial::Origin)?;
            let graph = self.session.home.graph_runtime();
            let branch = home_branch_observation(graph, self.session.branch())
                .map_err(ForkDenial::BranchObservation)?;
            Ok(branch_obligations_open(graph, &branch))
        })?
    }
}

/// What a fork's handles share whatever program types them.
pub(super) struct ForkCustody {
    pub(super) environments: Arc<EnvironmentForks>,
    close_lease: EnvironmentForkCloseLease,
    pub(super) commit_watch: Arc<CommitWatchRegistry>,
    pub(super) transaction_taps: Arc<TransactionTapRegistry>,
    auto_key_claims: Arc<crate::session::auto_key::AutoKeyClaims>,
    pub(super) retention: HomeForkRetention,
    pub(super) entry: HomeForkEntry,
    pub(super) branch: WorthQueryProductBranch,
}

impl ForkCustody {
    pub(super) fn id(&self) -> HomeForkId {
        self.entry.id
    }

    pub(super) fn manifest(&self) -> &HomeForkManifest {
        &self.entry.manifest
    }

    /// The fork as it is recorded now.
    pub(super) fn current(&self) -> Result<HomeForkEntry, ForkDenial> {
        Ok(self.environments.catalog().entry(self.id())?)
    }

    /// The handle state of the recorded fork `home` holds.
    pub(super) fn of<S, Program>(
        home: &SessionHome<'_, S, Program>,
        entry: HomeForkEntry,
    ) -> Result<Self, ForkDenial> {
        let environments = home.environments();
        let branch = environments
            .working_branch(&entry)
            .ok_or(ForkDenial::ForkExpired)?;
        Ok(Self {
            environments: Arc::clone(environments),
            close_lease: home.holds().register_environment_fork(),
            commit_watch: Arc::clone(home.commit_watch()),
            transaction_taps: Arc::clone(home.transaction_taps()),
            auto_key_claims: Arc::clone(home.auto_key_claims()),
            retention: environments.catalog().retention()?,
            branch: home_product_branch(branch),
            entry,
        })
    }

    pub(super) fn active_pin<
        S: worth_query_declaration::facade::application_schema::ApplicationSchema,
    >(
        &self,
        graph: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    ) -> Result<worth_runtime_world::facade::PinId, ForkDenial> {
        super::maintenance::require_active_lease(graph, &self.retention, &self.current()?)
    }

    pub(super) fn require_forker<S>(
        &self,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
    ) -> Result<(), ForkDenial> {
        require_forker(self.manifest(), principal)
    }
}

/// Only the principal that created the fork, while it is authenticated.
pub(super) fn require_forker<S>(
    manifest: &HomeForkManifest,
    principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
) -> Result<(), ForkDenial> {
    let identity = principal.identity();
    if principal.is_expired() {
        return Err(ForkDenial::AuthenticationExpired);
    }
    if principal.confinement().is_some()
        || identity.issuer() != manifest.forker.issuer()
        || identity.subject() != manifest.forker.subject()
    {
        return Err(ForkDenial::NotForker);
    }
    Ok(())
}

impl<P: InstallableProgram, Posture, Promotion> Fork<P, Posture, Promotion> {
    pub(super) fn from_parts(
        runtime: WorthQueryProgramApplicationRuntime<P::Schema, P>,
        global: Option<Arc<GlobalQueryApplication<P::Schema>>>,
        custody: ForkCustody,
        branch_authorization: Option<Arc<BranchAuthorization<P::Schema>>>,
        fork_authorization: Option<Arc<ForkAuthorization<P::Schema>>>,
    ) -> Self {
        Self {
            runtime,
            global,
            custody,
            branch_authorization,
            fork_authorization,
            kind: PhantomData,
        }
    }

    pub fn name(&self) -> &str {
        &self.custody.manifest().name
    }

    /// The fork's own domain. An identity of another environment never equals
    /// one this domain separates.
    pub fn incarnation_domain(&self) -> worth_foundational::facade::HomeIncarnationDomain {
        self.custody.manifest().domain
    }

    /// Where the fork's lease is. `Expiring` refuses new sessions and keeps
    /// the ones already open.
    pub fn lease_state(&self) -> LeaseState {
        match self.custody.entry.pin {
            Some(pin) => self.custody.retention.state(pin),
            None => LeaseState::Expired,
        }
    }

    /// The fork's own branch and its record's identity, for a promotion of it.
    pub(in crate::application_home) fn promoted_branch(&self) -> (WorthQueryProductBranch, u64) {
        (self.custody.branch, self.custody.id().ordinal())
    }

    pub(super) fn graph(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<P::Schema> {
        self.runtime.runtime()
    }

    /// A Session acting in this fork as `principal`.
    pub fn session(
        &self,
        principal: &WorthQueryAuthenticatedExternalPrincipal<P::Schema>,
        scope: &WorthQueryRequestScope,
    ) -> Result<ForkSession<'_, P>, ForkDenial> {
        if principal.is_expired() {
            return Err(ForkDenial::AuthenticationExpired);
        }
        let clock = self.graph().runtime_clock().admission_clock();
        if !clock.same_clock(principal.clock()) || !clock.same_clock(scope.clock()) {
            return Err(ForkDenial::ForeignPrincipal);
        }
        let pin = self.custody.active_pin(self.graph())?;
        let loan = self
            .custody
            .retention
            .loan(pin)
            .map_err(|_| ForkDenial::ForkExpired)?;
        let session = WorthQueryHostSession::in_environment(
            SessionHome::of_runtime(
                &self.runtime,
                self.global.as_ref(),
                self.custody.close_lease.owner(),
                &self.custody.commit_watch,
                &self.custody.transaction_taps,
                &self.custody.auto_key_claims,
                &self.custody.environments,
                self.branch_authorization.as_ref(),
                self.fork_authorization.as_ref(),
            ),
            principal,
            scope,
            self.custody.branch,
        );
        Ok(ForkSession {
            session,
            _loan: loan,
        })
    }

    /// Release the fork, or return it with the refusal. A fork another reader
    /// or a child still holds is fenced now and released when they end.
    pub fn discard(self, auth: &AuthContext<P::Schema>) -> Result<(), (Self, ForkDenial)> {
        match self.release(auth) {
            Ok(()) => Ok(()),
            Err(denial) => Err((self, denial)),
        }
    }

    fn release(&self, auth: &AuthContext<P::Schema>) -> Result<(), ForkDenial> {
        self.custody.require_forker(auth.principal())?;
        let pin = self.custody.entry.pin.ok_or(ForkDenial::ForkExpired)?;
        let graph = self.graph();
        graph.with_funded_application_completion(
            auth.scope(),
            ExecutionAllocationPolicy::SystemAllocation,
            |phase| {
                let execution = phase.checked_execution_request_for(graph.product_runtime())?;
                let settlement =
                    ForkSettlement::enter(&self.custody.environments, graph, &phase, &execution);
                let observed = home_branch_observation(graph, self.custody.branch)
                    .map_err(ForkDenial::BranchObservation)?;
                let custody = lock_branch_obligation_fence(graph, &observed, &execution).map_err(|_| {
                    ForkDenial::BranchClose(
                        worth_query_execution::facade::product::WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled,
                    )
                })?;
                drop(observed);
                let expired = self.custody.retention.expire(pin)?;
                custody.record_retirement();
                if expired == LeaseState::Expired {
                    settlement.retire(self.custody.id())?;
                }
                Ok(())
            },
        )?
    }
}

impl<P: InstallableProgram, Promotion> Fork<P, Sandboxed, Promotion> {
    /// `principal` acting as `identity` inside this sandbox and nowhere else.
    /// The forker's ceiling bounds what it may do.
    pub fn impersonate(
        &self,
        principal: &WorthQueryAuthenticatedExternalPrincipal<P::Schema>,
        identity: WorthQueryExternalPrincipalIdentity,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryAuthenticatedExternalPrincipal<P::Schema>, ForkDenial> {
        let _turn = self.custody.environments.lifecycle();
        self.custody.active_pin(self.graph())?;
        if self.custody.manifest().principals != ForkPrincipalPolicy::ImpersonateInSandbox {
            return Err(ForkDenial::ImpersonationNotAllowed);
        }
        self.custody.require_forker(principal)?;
        let authorization = self
            .fork_authorization
            .clone()
            .or_else(|| P::fork_authorization().map(Arc::new))
            .ok_or(ForkDenial::AbilityNotDeclared(
                ForkAbility::ImpersonateInSandbox,
            ))?;
        let graph = self.graph();
        graph.with_funded_application_completion(
            scope,
            ExecutionAllocationPolicy::SystemAllocation,
            |phase| {
                let request = graph.request(principal, scope);
                authorization.require(ForkAbility::ImpersonateInSandbox, &request, &phase)
            },
        )??;
        Ok(impersonate_in_environment(
            principal,
            identity,
            self.incarnation_domain(),
        ))
    }
}
