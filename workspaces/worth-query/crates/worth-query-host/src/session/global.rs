//! The session's application-wide truth, shared by every environment.
mod cross_branch;
mod reader;
mod registry;
pub use reader::GlobalSnapshotReader;

use super::{WorthQueryAdvancementDenial, WorthQueryHostSession};
use std::sync::Arc;
use worth_foundational::facade::EnvironmentPosture;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationScopeBinding,
        ApplicationMutationScopeResolution,
    },
    application_schema::{
        fragment::{Fragment, Global, RecordSelection},
        ApplicationEntityRef, ApplicationSchema,
    },
};
pub use worth_query_execution::facade::application_installation::{
    GlobalAction, GlobalActionBuilder, GlobalCommitReceipt, GlobalFieldRead, GlobalQueryDenial,
};
use worth_query_execution::facade::{
    application_home_integration::{home_branch_observation, GovernedEnvironment},
    application_installation::GlobalQueryApplication,
};
use worth_runtime_world::facade::SubstrateWritePosture;
pub use worth_runtime_world::facade::{ExpectedSubstrateRev, SubstrateDenial, SubstrateSeq};

type ScopeField<S, B> =
    <<B as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<S>>::Field;

pub struct SessionGlobal<'session, 'home, S: ApplicationSchema, P> {
    session: &'session WorthQueryHostSession<'home, S, P>,
}

#[derive(Debug)]
pub enum SessionGlobalDenial {
    Unavailable,
    AuthorizationDenied,
    Advancement(WorthQueryAdvancementDenial),
    Substrate(SubstrateDenial),
    Operation(GlobalQueryDenial),
    /// The principal may not see this cross-branch result.
    CrossBranchDisclosureDenied,
    /// The deleted global record's key is referenced by this many live branches.
    StillReferencedByBranches(std::num::NonZeroUsize),
}

worth_query_admission::query_denial_report!(
    SessionGlobalDenial, "query.host.global", "The global operation did not complete.",
    match {
        Self::Unavailable => (NotFound),
        Self::AuthorizationDenied | Self::Substrate(SubstrateDenial::SandboxGlobalWrite) => (Authorization),
        Self::CrossBranchDisclosureDenied => (Authorization),
        Self::StillReferencedByBranches(_) | Self::Operation(GlobalQueryDenial::CrossBranchCustodyBusy) => (Conflict),
        Self::Operation(GlobalQueryDenial::CrossBranchUnavailable) => (Unavailable),
        Self::Substrate(SubstrateDenial::SubstrateHeadMoved { .. }) => (Conflict),
        Self::Substrate(_) => (Unavailable),
        Self::Advancement(cause) => (from cause),
        Self::Operation(GlobalQueryDenial::Registry(cause)) => (from cause),
        Self::Operation(_) => (Indeterminate),
    }
);

impl From<GlobalQueryDenial> for SessionGlobalDenial {
    fn from(cause: GlobalQueryDenial) -> Self {
        match cause {
            GlobalQueryDenial::Substrate(cause) => Self::Substrate(cause),
            GlobalQueryDenial::CrossBranchDisclosureDenied => Self::CrossBranchDisclosureDenied,
            GlobalQueryDenial::StillReferencedByBranches(count) => {
                Self::StillReferencedByBranches(count)
            }
            GlobalQueryDenial::AuthorizationDenied
            | GlobalQueryDenial::AuthorizationPolicy(_)
            | GlobalQueryDenial::AuthorizationPrincipal(_)
            | GlobalQueryDenial::AuthorizationIdentityEncode(_)
            | GlobalQueryDenial::AuthorizationIdentityDecode(_) => Self::AuthorizationDenied,
            cause => Self::Operation(cause),
        }
    }
}

impl<'home, S: ApplicationSchema, P> WorthQueryHostSession<'home, S, P> {
    /// Access the Home's live global records.
    pub fn global(&self) -> SessionGlobal<'_, 'home, S, P> {
        SessionGlobal { session: self }
    }
}

impl<'session, 'home, S: ApplicationSchema, P> SessionGlobal<'session, 'home, S, P> {
    pub fn action<B, E>(
        &self,
        entity: ApplicationEntityRef<S, E>,
        input: B::Input,
        scope: B::ScopeBinding,
    ) -> Result<GlobalActionBuilder<S, B, E>, SessionGlobalDenial>
    where
        B: ApplicationMutationBinding<S>,
        <ScopeField<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        Ok(self.app()?.action::<B, E>(entity, input, scope))
    }

    pub fn run<B>(
        &self,
        action: GlobalAction<S, B>,
    ) -> Result<GlobalCommitReceipt, SessionGlobalDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
        <ScopeField<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        self.run_at(None, action)
    }

    pub fn run_cas<B>(
        &self,
        expected: ExpectedSubstrateRev,
        action: GlobalAction<S, B>,
    ) -> Result<GlobalCommitReceipt, SessionGlobalDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
        <ScopeField<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        self.run_at(Some(expected), action)
    }

    fn run_at<B>(
        &self,
        expected: Option<ExpectedSubstrateRev>,
        action: GlobalAction<S, B>,
    ) -> Result<GlobalCommitReceipt, SessionGlobalDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
        <ScopeField<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        use SessionGlobalDenial as Denial;
        if self.session.settings.sandboxed_environment {
            return Err(Denial::Substrate(SubstrateDenial::SandboxGlobalWrite));
        }
        let principal = self.session.call_principal();
        let environment = self.environment(&principal)?;
        let posture = match environment
            .as_ref()
            .map(|environment| environment.isolation().posture())
        {
            Some(EnvironmentPosture::Sandboxed) => SubstrateWritePosture::Sandbox,
            _ => SubstrateWritePosture::Live,
        };
        posture.check().map_err(Denial::Substrate)?;
        let app = self.app()?;
        let scope = self.session.fresh_scope();
        self.session
            .with_funded_advancement(&scope, |phase| {
                let request = phase
                    .checked_execution_request_for(
                        self.session.home.graph_runtime().product_runtime(),
                    )
                    .map_err(Denial::Advancement)?;
                app.run(&request, &principal, posture, expected, action)
                    .map_err(Denial::from)
            })
            .map_err(Denial::Advancement)?
    }

    fn app(&self) -> Result<&'home GlobalQueryApplication<S>, SessionGlobalDenial> {
        self.session
            .home
            .global()
            .map(Arc::as_ref)
            .ok_or(SessionGlobalDenial::Unavailable)
    }

    pub(super) fn environment(
        &self,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
    ) -> Result<Option<Arc<GovernedEnvironment>>, SessionGlobalDenial> {
        use SessionGlobalDenial as Denial;
        let graph = self.session.home.graph_runtime();
        let selected = home_branch_observation(graph, self.session.branch())
            .map_err(|_| Denial::Unavailable)?;
        let environment = graph
            .product_runtime()
            .environment_of(selected.branch_identity().name().as_str());
        if principal.is_expired()
            || !graph
                .runtime_clock()
                .admission_clock()
                .same_clock(principal.clock())
            || principal.binding_identity() != &graph.installed_schema().binding_identity()
            || principal.confinement().is_some_and(|domain| {
                environment
                    .as_ref()
                    .is_none_or(|environment| environment.domain() != domain)
            })
        {
            return Err(Denial::AuthorizationDenied);
        }
        Ok(environment)
    }
}
