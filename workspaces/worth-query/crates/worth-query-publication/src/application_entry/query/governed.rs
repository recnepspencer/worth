use crate::application_entry::query::governance::QueryGovernance;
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
    WorthQueryApplicationProjection, WorthQueryApprovedElevation,
};

use crate::domain_computation::WorthQueryPublishedApplicationResult;

use super::{WorthQueryApplicationQueryRequest, WorthQueryApplicationRequestQueryDenial};

type Binding<Schema, Intent> = <Intent as ApplicationQueryIntent<Schema>>::Binding;
type Query<Schema, Intent> = <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Query;
type QueryResult<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Scope<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding as worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding<Schema>>::Scope;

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
    pub fn execute_governed<Capability, Operation, Input>(
        self,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
    ) -> Result<
        WorthQueryPublishedApplicationResult<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.execute_with_approval(QueryGovernance::Capability {
            capability,
            operation,
            input,
        })
    }

    pub fn execute_approved<Capability, Operation, Input>(
        self,
        approved: &WorthQueryApprovedElevation,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
    ) -> Result<
        WorthQueryPublishedApplicationResult<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.execute_with_approval(QueryGovernance::ApprovedElevation {
            approved,
            capability,
            operation,
            input,
        })
    }

    pub fn execute_governed_in_advancement<Capability, Operation, Input>(
        self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
    ) -> Result<
        WorthQueryPublishedApplicationResult<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.execute_with_approval_in_advancement(
            phase,
            QueryGovernance::Capability {
                capability,
                operation,
                input,
            },
        )
    }

    pub fn execute_approved_in_advancement<Capability, Operation, Input>(
        self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        approved: &WorthQueryApprovedElevation,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
    ) -> Result<
        WorthQueryPublishedApplicationResult<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.execute_with_approval_in_advancement(
            phase,
            QueryGovernance::ApprovedElevation {
                approved,
                capability,
                operation,
                input,
            },
        )
    }

    fn execute_with_approval<Capability, Operation, Input>(
        self,
        governance: QueryGovernance<'_, Schema, Capability, Operation, Input>,
    ) -> Result<
        WorthQueryPublishedApplicationResult<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationRequestQueryDenial,
    >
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
                self.execute_with_approval_in_advancement(&phase, governance)
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }

    fn execute_with_approval_in_advancement<Capability, Operation, Input>(
        self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        governance: QueryGovernance<'_, Schema, Capability, Operation, Input>,
    ) -> Result<
        WorthQueryPublishedApplicationResult<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.with_admitted_governed_query(
            phase,
            governance,
            |application, binding, external, plan| {
                super::admitted::execute_admitted_query(phase, application, binding, external, plan)
            },
        )
    }
}
