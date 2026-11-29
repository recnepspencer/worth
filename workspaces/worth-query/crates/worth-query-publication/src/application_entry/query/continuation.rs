//! Public protected pages delegate the canonical admission and cursor owners.
use crate::application_entry::query::governance::QueryGovernance;
use std::num::NonZeroUsize;

use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationOperationRef, ApplicationSchema,
        ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationContinuationPageResult,
    WorthQueryApplicationProjection, WorthQueryApplicationQueryAccessContext,
    WorthQueryApplicationQueryContinuation, WorthQueryApplicationQueryResumeControls,
    WorthQueryApprovedElevation, WorthQueryPrimaryGraphApplicationRuntime,
    WorthQueryPrincipalResolutionMode, WorthQueryProductQueryControls,
};

use super::{WorthQueryApplicationQueryRequest, WorthQueryApplicationRequestQueryDenial};

type Binding<Schema, Intent> = <Intent as ApplicationQueryIntent<Schema>>::Binding;
type Query<Schema, Intent> = <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Query;
type Parameters<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ParameterBinding as ApplicationStructuredValueBinding>::Value;
type QueryResult<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Principal<Schema, Intent> =
    <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Principal;
type PrincipalIdentity<Schema, Intent> =
    <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity;
type Scope<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding as worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding<Schema>>::Scope;

type Page<Schema, Intent> = WorthQueryApplicationContinuationPageResult<
    Schema,
    Query<Schema, Intent>,
    Parameters<Schema, Intent>,
    QueryResult<Schema, Intent>,
    Scope<Schema, Intent>,
>;
type Continuation<Schema, Intent> = WorthQueryApplicationQueryContinuation<
    Schema,
    Query<Schema, Intent>,
    Parameters<Schema, Intent>,
    QueryResult<Schema, Intent>,
    Scope<Schema, Intent>,
>;
type Plan<'a, Schema, Intent> = WorthQueryAdmittedApplicationQueryPlan<
    'a,
    Schema,
    Query<Schema, Intent>,
    Parameters<Schema, Intent>,
    QueryResult<Schema, Intent>,
    Principal<Schema, Intent>,
    PrincipalIdentity<Schema, Intent>,
    Scope<Schema, Intent>,
>;

impl<Schema, Intent> WorthQueryApplicationQueryRequest<'_, '_, '_, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            Schema,
            <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
    QueryResult<Schema, Intent>: WorthQueryApplicationProjection<Schema, Query<Schema, Intent>>,
{
    pub fn page(
        self,
        page_width: NonZeroUsize,
    ) -> Result<Page<Schema, Intent>, WorthQueryApplicationRequestQueryDenial> {
        self.execute_page(None, page_width)
    }

    pub fn resume(
        self,
        continuation: Continuation<Schema, Intent>,
        page_width: NonZeroUsize,
    ) -> Result<Page<Schema, Intent>, WorthQueryApplicationRequestQueryDenial> {
        self.execute_page(Some(continuation), page_width)
    }

    fn execute_page(
        self,
        continuation: Option<Continuation<Schema, Intent>>,
        page_width: NonZeroUsize,
    ) -> Result<Page<Schema, Intent>, WorthQueryApplicationRequestQueryDenial> {
        let application = self.application;
        let request_scope = self.scope;
        application
            .with_application_advancement(request_scope, |phase| {
                if self.retained.is_some() || self.limits.is_some() || self.root_window.is_some() {
                    return Err(WorthQueryApplicationRequestQueryDenial::RequestMode);
                }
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
                self.application
                    .resolve_application_query_limits(binding.limits())
                    .narrow(page_width)
                    .map_err(WorthQueryApplicationRequestQueryDenial::Limit)?;
                let selected = self
                    .application
                    .on_branch(self.branch)
                    .select(&phase)
                    .map_err(WorthQueryApplicationRequestQueryDenial::ProductSelection)?;
                let principal = selected
                    .resolve_authenticated_principal(
                        &phase,
                        binding.principal_binding(),
                        self.principal,
                        self.scope,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .map_err(WorthQueryApplicationRequestQueryDenial::PrincipalResolution)?;
                let (scope_field, scope_value) =
                    scope_binding.into_field_parts(principal.principal_identity());
                let scope = selected
                    .resolve_entity(
                        &phase,
                        scope_field,
                        scope_value,
                        self.scope,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .map_err(WorthQueryApplicationRequestQueryDenial::ScopeResolution)?;
                let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
                let query = binding.into_query();
                let plan = match continuation {
                    None => selected.admit_application_query_continuation(
                        &phase,
                        &query,
                        &access,
                        parameters,
                        WorthQueryProductQueryControls::new(page_width, self.scope),
                    ),
                    Some(continuation) => self.application.readmit_application_query_continuation(
                        &phase,
                        &query,
                        &access,
                        parameters,
                        continuation,
                        WorthQueryApplicationQueryResumeControls::new(page_width, self.scope),
                    ),
                }
                .map_err(WorthQueryApplicationRequestQueryDenial::Admission)?;
                self.application
                    .execute_application_query_continuation_page(&phase, plan)
                    .map_err(WorthQueryApplicationRequestQueryDenial::ContinuationExecution)
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }
    /// Fresh capability and independent READ admission precede first-page metadata.
    pub fn page_governed<Capability, Operation, Input>(
        self,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
        page_width: NonZeroUsize,
    ) -> Result<Page<Schema, Intent>, WorthQueryApplicationRequestQueryDenial>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.page_with_governance(
            QueryGovernance::Capability {
                capability,
                operation,
                input,
            },
            page_width,
        )
    }
    /// Resumes the retained page data through current governance and ordinary finalization.
    #[allow(clippy::too_many_arguments)]
    pub fn resume_governed<Capability, Operation, Input>(
        self,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
        continuation: Continuation<Schema, Intent>,
        page_width: NonZeroUsize,
    ) -> Result<Page<Schema, Intent>, WorthQueryApplicationRequestQueryDenial>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.with_continuation_plan(
            QueryGovernance::Capability {
                capability,
                operation,
                input,
            },
            Some(continuation),
            page_width,
            |phase, application, plan| {
                application.execute_application_query_continuation_page(phase, plan)
            },
        )?
        .map_err(WorthQueryApplicationRequestQueryDenial::ContinuationExecution)
    }
    /// Fresh capability and independent READ admission precede first-page metadata.
    pub fn page_approved<Capability, Operation, Input>(
        self,
        approved: &WorthQueryApprovedElevation,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
        page_width: NonZeroUsize,
    ) -> Result<Page<Schema, Intent>, WorthQueryApplicationRequestQueryDenial>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.page_with_governance(
            QueryGovernance::ApprovedElevation {
                approved,
                capability,
                operation,
                input,
            },
            page_width,
        )
    }
    /// Consumes the actual cursor and freshly admits its next page before invoking the callback.
    #[allow(clippy::too_many_arguments)]
    pub fn readmit_resume_approved<Capability, Operation, Input, Output>(
        self,
        approved: &WorthQueryApprovedElevation,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
        continuation: Continuation<Schema, Intent>,
        page_width: NonZeroUsize,
        after_readmission: impl for<'admitted> FnOnce(
            &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
            &'admitted WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            Plan<'admitted, Schema, Intent>,
        ) -> Output,
    ) -> Result<Output, WorthQueryApplicationRequestQueryDenial>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.with_continuation_plan(
            QueryGovernance::ApprovedElevation {
                approved,
                capability,
                operation,
                input,
            },
            Some(continuation),
            page_width,
            after_readmission,
        )
    }

    fn page_with_governance<Capability, Operation, Input>(
        self,
        governance: QueryGovernance<'_, Schema, Capability, Operation, Input>,
        page_width: NonZeroUsize,
    ) -> Result<Page<Schema, Intent>, WorthQueryApplicationRequestQueryDenial>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.with_continuation_plan(governance, None, page_width, |phase, application, plan| {
            application.execute_application_query_continuation_page(phase, plan)
        })?
        .map_err(WorthQueryApplicationRequestQueryDenial::ContinuationExecution)
    }

    #[allow(clippy::too_many_arguments)]
    fn with_continuation_plan<Capability, Operation, Input, Output>(
        self,
        governance: QueryGovernance<'_, Schema, Capability, Operation, Input>,
        continuation: Option<Continuation<Schema, Intent>>,
        page_width: NonZeroUsize,
        after_readmission: impl for<'admitted> FnOnce(
            &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
            &'admitted WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            Plan<'admitted, Schema, Intent>,
        ) -> Output,
    ) -> Result<Output, WorthQueryApplicationRequestQueryDenial>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        let application = self.application;
        let request_scope = self.scope;
        application
            .with_application_advancement(request_scope, |phase| {
                if self.retained.is_some() || self.limits.is_some() {
                    return Err(WorthQueryApplicationRequestQueryDenial::RequestMode);
                }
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
                self.application
                    .resolve_application_query_limits(binding.limits())
                    .narrow(page_width)
                    .map_err(WorthQueryApplicationRequestQueryDenial::Limit)?;
                let selected = self
                    .application
                    .on_branch(self.branch)
                    .select(&phase)
                    .map_err(WorthQueryApplicationRequestQueryDenial::ProductSelection)?;
                let installed_governance = governance
                    .install(self.application)
                    .map_err(WorthQueryApplicationRequestQueryDenial::CapabilityInstallation)?
                    .ok_or(WorthQueryApplicationRequestQueryDenial::RequestMode)?;
                let principal = selected
                    .resolve_authenticated_principal(
                        &phase,
                        binding.principal_binding(),
                        self.principal,
                        self.scope,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .map_err(WorthQueryApplicationRequestQueryDenial::PrincipalResolution)?;
                let capability_access = installed_governance
                    .admit(&selected, &phase, &principal, self.scope)
                    .map_err(WorthQueryApplicationRequestQueryDenial::CapabilityAdmission)?;
                let (scope_field, scope_value) =
                    scope_binding.into_field_parts(principal.principal_identity());
                let scope = selected
                    .resolve_entity(
                        &phase,
                        scope_field,
                        scope_value,
                        self.scope,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .map_err(WorthQueryApplicationRequestQueryDenial::ScopeResolution)?;
                let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
                let query = binding.into_query();
                let plan = match continuation {
                    Some(continuation) => self
                        .application
                        .readmit_governed_application_query_continuation(
                            &phase,
                            &query,
                            &access,
                            capability_access,
                            parameters,
                            continuation,
                            WorthQueryApplicationQueryResumeControls::new(page_width, self.scope),
                        ),
                    None => selected.admit_governed_application_query_continuation(
                        &phase,
                        &query,
                        &access,
                        capability_access,
                        parameters,
                        WorthQueryProductQueryControls::new(page_width, self.scope),
                    ),
                }
                .map_err(WorthQueryApplicationRequestQueryDenial::Admission)?;
                Ok(after_readmission(&phase, self.application, plan))
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }
}
