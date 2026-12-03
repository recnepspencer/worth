//! Ordinary query execution entry with single-entry warm point-read fast path
//! and positive-only standing admission recording.
use super::*;
use super::admitted::{QueryPlanInputs, RequestPlan};
use super::governance::QueryGovernance;
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

impl<'application, 'principal, 'scope, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
{
    pub(super) fn execute_ordinary_in_advancement(
        self,
        phase: &AdvancementPhase<'_>,
    ) -> Result<
        WorthQueryPublishedApplicationResult<
            <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
            <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
        >,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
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

        let warm_eligible_request = !self.retain_expression_context
            && !self.retain_projection_for_inspection
            && self.root_window.is_none()
            && self.limits.is_none();
        let fallback_scope = if warm_eligible_request {
            match self.application.try_execute_warm_point_read::<Intent::Binding>(
                phase,
                self.branch,
                self.retained.as_deref(),
                &binding,
                self.principal,
                self.scope,
                &parameters,
                scope_binding,
            ) {
                Ok(result) => {
                    return Ok(publish_application_result(result));
                }
                Err(fallback) => fallback,
            }
        } else {
            worth_query_execution::facade::primary_graph::WarmPointReadFallback::Unconsumed(
                scope_binding,
            )
        };

        let is_pinned = self.retained.is_some();
        let parts = super::admitted::PreparedQueryRequest {
            application: self.application,
            principal: self.principal,
            scope: self.scope,
            branch: self.branch,
            retained: self.retained,
            limits: self.limits,
            retain_expression_context: self.retain_expression_context,
            retain_projection_for_inspection: self.retain_projection_for_inspection,
            root_window: self.root_window,
        };
        parts.with_prepared_query_plan::<Intent::Binding, _, _, _, _, _>(
            phase,
            binding,
            parameters,
            |principal_identity| fallback_scope.into_field_parts(principal_identity),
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
             ()| match retained {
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
            },
            |application, binding, external, plan| {
                execute_ordinary_admitted_query(phase, application, binding, external, is_pinned, plan)
            },
        )
    }
}

fn execute_ordinary_admitted_query<Schema, Binding>(
    phase: &AdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    binding: &WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
    external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    is_pinned: bool,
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
            .execute_application_query_one_shot_for_binding(
                phase, binding, external, is_pinned, plan,
            )
            .map_err(WorthQueryApplicationRequestQueryDenial::Execution)?
    };
    Ok(publish_application_result(result.into_admitted_disclosed()))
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
            .map_err(WorthQueryApplicationRequestQueryDenial::Execution)?
    };
    Ok(publish_application_result(result.into_admitted_disclosed()))
}
