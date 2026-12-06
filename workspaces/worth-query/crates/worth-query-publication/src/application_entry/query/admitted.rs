//! One private admission engine for execute, open, and explicit cold rebuild.
use super::*;
use worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding;
use worth_query_execution::facade::primary_graph::WorthQueryAdmittedApplicationQueryPlan;
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

use super::governance::{InstalledQueryGovernance, QueryGovernance};
mod row_disclosure;
use row_disclosure::{disclosed_query_scope, unavailable_query_root};
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::ApplicationQueryParameterSet,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationQueryAdmissionDenial, WorthQueryAuthenticatedPrincipal,
    WorthQueryOperationAuthorizationDenial, WorthQuerySelectedProductOperation,
};

type Scope<S, B> =
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope;
type Principal<S, B> = WorthQueryAuthenticatedPrincipal<
    S,
    <B as ApplicationQueryBinding<S>>::Principal,
    <B as ApplicationQueryBinding<S>>::PrincipalIdentity,
>;

struct QueryPlanInputs<'a, S, B>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
{
    selected: WorthQuerySelectedProductOperation<'a, S>,
    retained: Option<WorthQuerySelectedProductOperation<'a, S>>,
    binding: &'a WorthQueryInstalledApplicationQueryBinding<S, B>,
    access: WorthQueryApplicationQueryAccessContext<
        'a,
        S,
        B::Principal,
        B::PrincipalIdentity,
        Scope<S, B>,
    >,
    parameters: ApplicationQueryParameterSet<B::Query>,
    controls: WorthQueryProductQueryControls<'a>,
}

pub(in crate::application_entry) type RequestPlan<'a, S, B> = WorthQueryAdmittedApplicationQueryPlan<
    'a, S, <B as ApplicationQueryBinding<S>>::Query,
    <<B as ApplicationQueryBinding<S>>::ParameterBinding as ApplicationStructuredValueBinding>::Value,
    <<B as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
    <B as ApplicationQueryBinding<S>>::Principal,
    <B as ApplicationQueryBinding<S>>::PrincipalIdentity,
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope,
>;
impl<'application, 'principal, 'scope, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
{
    pub(in crate::application_entry) fn with_admitted_query<T>(
        self,
        phase: &AdvancementPhase<'_>,
        perform: impl FnOnce(
            &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            &WorthQueryInstalledApplicationQueryBinding<Schema, Intent::Binding>,
            &WorthQueryAuthenticatedExternalPrincipal<Schema>,
            RequestPlan<'_, Schema, Intent::Binding>,
        ) -> Result<T, WorthQueryApplicationRequestQueryDenial>,
    ) -> Result<T, WorthQueryApplicationRequestQueryDenial>
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
    {
        self.with_query_plan(
            phase,
            QueryGovernance::<Schema, (), (), ()>::Ordinary,
            |_, _, _| Ok(()),
            |QueryPlanInputs {
                 selected,
                 retained,
                 binding,
                 access,
                 parameters,
                 controls,
             },
             ()| {
                match retained {
                    Some(retained) => selected.admit_retained_application_query(
                        phase,
                        retained,
                        binding.query(),
                        &access,
                        parameters,
                        controls,
                    ),
                    None => selected.admit_application_query(
                        phase,
                        binding.query(),
                        &access,
                        parameters,
                        controls,
                    ),
                }
            },
            perform,
        )
    }

    pub(super) fn with_admitted_governed_query<Capability, Operation, Input, T>(
        self,
        phase: &AdvancementPhase<'_>,
        governance: QueryGovernance<'_, Schema, Capability, Operation, Input>,
        perform: impl FnOnce(
            &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            &WorthQueryInstalledApplicationQueryBinding<Schema, Intent::Binding>,
            &WorthQueryAuthenticatedExternalPrincipal<Schema>,
            RequestPlan<'_, Schema, Intent::Binding>,
        ) -> Result<T, WorthQueryApplicationRequestQueryDenial>,
    ) -> Result<T, WorthQueryApplicationRequestQueryDenial>
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent::Binding>>
            + 'static,
    {
        let request = self.scope;
        self.with_query_plan(
            phase,
            governance,
            |installed, selected, principal| {
                installed
                    .expect("governed query requires capability")
                    .admit(selected, phase, principal, request)
            },
            |QueryPlanInputs {
                 selected,
                 retained,
                 binding,
                 access,
                 parameters,
                 controls,
             },
             capability| {
                match retained {
                    Some(retained) => selected.admit_retained_governed_application_query(
                        phase,
                        retained,
                        binding.query(),
                        &access,
                        capability,
                        parameters,
                        controls,
                    ),
                    None => selected.admit_governed_application_query(
                        phase,
                        binding.query(),
                        &access,
                        capability,
                        parameters,
                        controls,
                    ),
                }
            },
            perform,
        )
    }

    fn with_query_plan<T, C, O, I, A>(
        self,
        phase: &AdvancementPhase<'_>,
        governance: QueryGovernance<'_, Schema, C, O, I>,
        admit_capability: impl FnOnce(
            Option<InstalledQueryGovernance<'_, Schema, C, O, I>>,
            &WorthQuerySelectedProductOperation<'_, Schema>,
            &Principal<Schema, Intent::Binding>,
        ) -> Result<A, WorthQueryOperationAuthorizationDenial>,
        admit_plan: impl for<'plan> FnOnce(
            QueryPlanInputs<'plan, Schema, Intent::Binding>,
            A,
        ) -> Result<
            RequestPlan<'plan, Schema, Intent::Binding>,
            WorthQueryApplicationQueryAdmissionDenial,
        >,
        perform: impl FnOnce(
            &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            &WorthQueryInstalledApplicationQueryBinding<Schema, Intent::Binding>,
            &WorthQueryAuthenticatedExternalPrincipal<Schema>,
            RequestPlan<'_, Schema, Intent::Binding>,
        ) -> Result<T, WorthQueryApplicationRequestQueryDenial>,
    ) -> Result<T, WorthQueryApplicationRequestQueryDenial>
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let parameters = self
            .intent
            .prepare_parameters()
            .map_err(WorthQueryApplicationRequestQueryDenial::InputPreparation)?;
        let scope_binding = self.intent.into_scope();
        let binding = self
            .application
            .installed_schema()
            .installed_query_binding::<Intent::Binding>()
            .map_err(WorthQueryApplicationRequestQueryDenial::BindingInstallation)?;
        let limits = match self.limits {
            Some(maximum_results) => self
                .application
                .resolve_application_query_limits(binding.limits())
                .narrow(maximum_results)
                .map_err(WorthQueryApplicationRequestQueryDenial::Limit)?,
            None => self
                .application
                .resolve_application_query_limits(binding.limits()),
        };
        let selected = self
            .application
            .on_branch(self.branch)
            .select(phase)
            .map_err(WorthQueryApplicationRequestQueryDenial::ProductSelection)?;
        let retained = match self.retained.as_ref() {
            Some(observation) => Some(
                self.application
                    .select_application_read_observation(phase, observation)
                    .map_err(WorthQueryApplicationRequestQueryDenial::ProductSelection)?,
            ),
            None => None,
        };
        let governance = governance
            .install(self.application)
            .map_err(WorthQueryApplicationRequestQueryDenial::CapabilityInstallation)?;
        let principal = selected
            .resolve_application_query_principal(
                phase,
                binding.principal_binding(),
                self.principal,
                self.scope,
                retained.is_none().then(|| binding.query().identity()),
            )
            .map_err(WorthQueryApplicationRequestQueryDenial::PrincipalResolution)?;
        let authority = admit_capability(governance, &selected, &principal)
            .map_err(WorthQueryApplicationRequestQueryDenial::CapabilityAdmission)?;
        let (scope_field, scope_value) =
            scope_binding.into_field_parts(principal.principal_identity());
        let row_root = disclosed_query_scope(binding.query().read_graph(), binding.query().scope_entity());
        let scope_denial = |cause| {
            let ordinary = WorthQueryApplicationRequestQueryDenial::ScopeResolution(cause);
            if row_root && ordinary.is_not_found() {
                unavailable_query_root()
            } else {
                ordinary
            }
        };
        let (scope, mut scope_read) = if retained.is_none()
            && binding
                .query()
                .read_graph()
                .managed_index_selection()
                .is_none()
        {
            let (scope, read) = selected
                .resolve_query_read_scope(phase, scope_field, scope_value, self.scope)
                .map_err(scope_denial)?;
            (scope, Some(read))
        } else {
            let scope = selected
                .resolve_entity(
                    phase,
                    scope_field,
                    scope_value,
                    self.scope,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .map_err(scope_denial)?;
            (scope, None)
        };
        let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
        let query_maximum = NonZeroUsize::new(binding.query().read_graph().maximum_result_count())
            .unwrap_or(NonZeroUsize::MAX);
        let maximum_results = limits.maximum_results().min(query_maximum);

        let controls = WorthQueryProductQueryControls::new(maximum_results, self.scope);
        let plan = admit_plan(
            QueryPlanInputs {
                selected,
                retained,
                binding: &binding,
                access,
                parameters,
                controls,
            },
            authority,
        )
        .map_err(WorthQueryApplicationRequestQueryDenial::Admission)?;
        let plan = if scope_read.is_some() {
            plan.with_scope_read_custody(&mut scope_read)
        } else {
            plan
        };
        let plan = if self.retain_expression_context {
            plan.retain_expression_context()
        } else {
            plan
        };
        let plan = if self.retain_projection_for_inspection {
            plan.retain_projection_for_inspection()
        } else {
            plan
        };
        let plan = match self.root_window {
            // A managed-index, orbit or component selection has its own order
            // or whole-set metadata, which an identity-keyed window would break.
            Some(_) if !pages_by_root_window(binding.query().read_graph()) => {
                return Err(WorthQueryApplicationRequestQueryDenial::RequestMode);
            }
            Some(window) => plan.with_root_window(window),
            None => plan,
        };
        perform(self.application, &binding, self.principal, plan)
    }
}

/// Keep ordinary failure vocabulary while selecting the installed binding's executor.
pub(super) fn execute_admitted_query<Schema, Binding>(
    phase: &AdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    binding: &WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
    external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    plan: RequestPlan<'_, Schema, Binding>,
) -> Result<
    WorthQueryPublishedApplicationResult<
        Binding::Query,
        <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value,
    >,
    WorthQueryApplicationRequestQueryDenial,
>
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
    <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value:
        WorthQueryApplicationProjection<Schema, Binding::Query>,
{
    let result = if binding
        .query()
        .read_graph()
        .managed_index_selection()
        .is_some()
    {
        application
            .execute_application_query_binding_one_shot(phase, binding, external, plan)
            .map_err(WorthQueryApplicationRequestQueryDenial::ManagedIndex)?
    } else {
        application
            .execute_application_query_one_shot(phase, plan)
            .map_err(|cause| {
                use worth_query_execution::facade::primary_graph::WorthQueryApplicationOneShotDenialKind as Kind;
                if disclosed_query_scope(binding.query().read_graph(), binding.query().scope_entity())
                    && (cause.kind() == Kind::ProjectionUnavailable || cause.scope_freshness().is_some())
                {
                    unavailable_query_root()
                } else {
                    WorthQueryApplicationRequestQueryDenial::Execution(cause)
                }
            })?
    };
    Ok(publish_application_result(result.into_admitted_disclosed()))
}

/// Whether a read's roots can be windowed: only selections whose order is the
/// read's declared ordering then root identity, with no whole-set metadata.
fn pages_by_root_window(
    graph: &worth_query_installation::facade::WorthQueryInstalledGraphReadContract,
) -> bool {
    graph.managed_index_selection().is_none()
        && graph.orbit().is_none()
        && graph.component_selection().is_none()
}
