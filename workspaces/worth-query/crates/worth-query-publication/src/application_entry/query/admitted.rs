//! One private admission engine for execute, open, and explicit cold rebuild.
use super::*;
use worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding;
use worth_query_execution::facade::primary_graph::WorthQueryAdmittedApplicationQueryPlan;
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

use super::governance::{InstalledQueryGovernance, QueryGovernance};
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

pub(super) struct QueryPlanInputs<'a, S, B>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
{
    pub(super) selected: WorthQuerySelectedProductOperation<'a, S>,
    pub(super) retained: Option<WorthQuerySelectedProductOperation<'a, S>>,
    pub(super) binding: &'a WorthQueryInstalledApplicationQueryBinding<S, B>,
    pub(super) access: WorthQueryApplicationQueryAccessContext<
        'a,
        S,
        B::Principal,
        B::PrincipalIdentity,
        Scope<S, B>,
    >,
    pub(super) parameters: ApplicationQueryParameterSet<B::Query>,
    pub(super) controls: WorthQueryProductQueryControls<'a>,
}

pub(super) struct PreparedQueryRequest<'application, 'principal, 'scope, Schema> {
    pub(super) application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    pub(super) principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
    pub(super) scope: &'scope WorthQueryRequestScope,
    pub(super) branch: worth_query_execution::facade::product::WorthQueryProductBranch,
    pub(super) retained: Option<Arc<WorthQueryApplicationReadObservation>>,
    pub(super) limits: Option<NonZeroUsize>,
    pub(super) retain_expression_context: bool,
    pub(super) retain_projection_for_inspection: bool,
    pub(super) root_window:
        Option<worth_query_execution::facade::primary_graph::WorthQueryApplicationRootWindow>,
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

    pub(super) fn with_admitted_governed_query<
        Capability,
        Operation,
        Input,
        T,
    >(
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
        PreparedQueryRequest {
            application: self.application,
            principal: self.principal,
            scope: self.scope,
            branch: self.branch,
            retained: self.retained,
            limits: self.limits,
            retain_expression_context: self.retain_expression_context,
            retain_projection_for_inspection: self.retain_projection_for_inspection,
            root_window: self.root_window,
        }
        .with_prepared_query_plan::<Intent::Binding, _, _, _, _, _>(
            phase,
            binding,
            parameters,
            |principal_identity| scope_binding.into_field_parts(principal_identity),
            governance,
            admit_capability,
            admit_plan,
            perform,
        )
    }
}

impl<'application, 'principal, 'scope, Schema>
    PreparedQueryRequest<'application, 'principal, 'scope, Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_prepared_query_plan<Binding, T, C, O, I, A>(
        self,
        phase: &AdvancementPhase<'_>,
        binding: WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
        parameters: ApplicationQueryParameterSet<Binding::Query>,
        resolve_scope: impl FnOnce(
            &Binding::PrincipalIdentity,
        ) -> (
            <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Field,
            <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Value,
        ),
        governance: QueryGovernance<'_, Schema, C, O, I>,
        admit_capability: impl FnOnce(
            Option<InstalledQueryGovernance<'_, Schema, C, O, I>>,
            &WorthQuerySelectedProductOperation<'_, Schema>,
            &Principal<Schema, Binding>,
        ) -> Result<A, WorthQueryOperationAuthorizationDenial>,
        admit_plan: impl for<'plan> FnOnce(
            QueryPlanInputs<'plan, Schema, Binding>,
            A,
        ) -> Result<RequestPlan<'plan, Schema, Binding>, WorthQueryApplicationQueryAdmissionDenial>,
        perform: impl FnOnce(
            &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            &WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
            &WorthQueryAuthenticatedExternalPrincipal<Schema>,
            RequestPlan<'_, Schema, Binding>,
        ) -> Result<T, WorthQueryApplicationRequestQueryDenial>,
    ) -> Result<T, WorthQueryApplicationRequestQueryDenial>
    where
        Binding: ApplicationQueryBinding<Schema>,
        Binding::ScopeBinding:
            ApplicationQueryScopeResolution<Schema, Binding::PrincipalIdentity>,
    {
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
            .resolve_authenticated_principal(
                phase,
                binding.principal_binding(),
                self.principal,
                self.scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(WorthQueryApplicationRequestQueryDenial::PrincipalResolution)?;
        let authority = admit_capability(governance, &selected, &principal)
            .map_err(WorthQueryApplicationRequestQueryDenial::CapabilityAdmission)?;
        let (scope_field, scope_value) = resolve_scope(principal.principal_identity());
        let scope = selected
            .resolve_entity(
                phase,
                scope_field,
                scope_value,
                self.scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(WorthQueryApplicationRequestQueryDenial::ScopeResolution)?;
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

pub(super) use super::warm_point_read::execute_admitted_query;

/// Whether a read's roots can be windowed: only selections whose order is the
/// read's declared ordering then root identity, with no whole-set metadata.
fn pages_by_root_window(
    graph: &worth_query_installation::facade::WorthQueryInstalledGraphReadContract,
) -> bool {
    graph.managed_index_selection().is_none()
        && graph.orbit().is_none()
        && graph.component_selection().is_none()
}
