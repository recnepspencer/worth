//! Shared live request preparation before any subscription is opened.
use super::governance::{InstalledQueryGovernance, QueryGovernance};
use super::*;
use crate::application_entry::{
    WorthQueryApplicationLiveLimits, WorthQueryApplicationLiveOpenRequestDenial as Denial,
};
use worth_query_declaration::facade::application_query::{
    ApplicationQueryParameterSet, ApplicationQueryScopeBinding,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationEntityIdentity, WorthQueryApplicationLiveControls,
    WorthQueryAuthenticatedPrincipal, WorthQueryOperationAuthorizationDenial,
    WorthQuerySelectedProductOperation,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

type Query<S, B> = <B as ApplicationQueryBinding<S>>::Query;
type Principal<S, B> = WorthQueryAuthenticatedPrincipal<
    S,
    <B as ApplicationQueryBinding<S>>::Principal,
    <B as ApplicationQueryBinding<S>>::PrincipalIdentity,
>;
type Scope<S, B> =
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope;

pub(super) struct LiveAdmission<'a, S, B, A>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
{
    pub(super) selected: WorthQuerySelectedProductOperation<'a, S>,
    pub(super) binding: WorthQueryInstalledApplicationQueryBinding<S, B>,
    pub(super) principal: Principal<S, B>,
    pub(super) scope: WorthQueryApplicationEntityIdentity<S, Scope<S, B>>,
    pub(super) parameters: ApplicationQueryParameterSet<Query<S, B>>,
    pub(super) controls: WorthQueryApplicationLiveControls,
    pub(super) authority: A,
}

impl<'a, S, Intent> WorthQueryApplicationQueryRequest<'a, '_, '_, S, Intent>
where
    S: ApplicationSchema,
    Intent: ApplicationQueryIntent<S>,
    <Intent::Binding as ApplicationQueryBinding<S>>::ScopeBinding: ApplicationQueryScopeResolution<
        S,
        <Intent::Binding as ApplicationQueryBinding<S>>::PrincipalIdentity,
    >,
{
    pub(super) fn admit_live<C, O, I, A>(
        self,
        phase: &AdvancementPhase<'_>,
        live_limits: WorthQueryApplicationLiveLimits,
        parameters: impl FnOnce(
            &Intent,
        ) -> Result<
            ApplicationQueryParameterSet<Query<S, Intent::Binding>>,
            Denial,
        >,
        governance: QueryGovernance<'_, S, C, O, I>,
        admit: impl FnOnce(
            Option<InstalledQueryGovernance<'_, S, C, O, I>>,
            &WorthQuerySelectedProductOperation<'a, S>,
            &Principal<S, Intent::Binding>,
        ) -> Result<A, WorthQueryOperationAuthorizationDenial>,
    ) -> Result<LiveAdmission<'a, S, Intent::Binding, A>, Denial> {
        if self.retained.is_some() {
            return Err(Denial::RetainedBasis);
        }
        let parameters = parameters(&self.intent)?;
        let scope_binding = self.intent.into_scope();
        let binding = self
            .application
            .installed_schema()
            .installed_query_binding::<Intent::Binding>()
            .map_err(Denial::BindingInstallation)?;
        let controls = live_limits.controls(self.scope)?;
        let maximum_results = NonZeroUsize::new(live_limits.maximum_results)
            .expect("validated live controls reject zero result limits");
        let binding_limits = match self.limits {
            Some(results) => self
                .application
                .resolve_application_query_limits(binding.limits())
                .narrow(results)
                .map_err(Denial::Limit)?,
            None => self
                .application
                .resolve_application_query_limits(binding.limits()),
        };
        binding_limits
            .narrow(maximum_results)
            .map_err(Denial::Limit)?;
        let selected = self
            .application
            .on_branch(self.branch)
            .select(phase)
            .map_err(Denial::ProductSelection)?;
        let governance = governance
            .install(self.application)
            .map_err(Denial::CapabilityInstallation)?;
        let principal = selected
            .resolve_authenticated_principal(
                phase,
                binding.principal_binding(),
                self.principal,
                self.scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(Denial::PrincipalResolution)?;
        let authority =
            admit(governance, &selected, &principal).map_err(Denial::CapabilityAdmission)?;
        let (scope_field, scope_value) =
            scope_binding.into_field_parts(principal.principal_identity());
        let scope = selected
            .resolve_entity(
                phase,
                scope_field,
                scope_value,
                self.scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(Denial::ScopeResolution)?;
        Ok(LiveAdmission {
            selected,
            binding,
            principal,
            scope,
            parameters,
            controls,
            authority,
        })
    }
}
