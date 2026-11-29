use super::governance::QueryGovernance;
use super::live_admission::LiveAdmission;
use super::*;
use crate::application_entry::WorthQueryApplicationLiveOpenRequestDenial;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase as AdvancementPhase;

impl<'application, 'principal, 'scope, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationLiveQueryIntent<Schema>,
{
    pub fn subscribe(
        self,
        live_limits: super::super::WorthQueryApplicationLiveLimits,
    ) -> Result<
        super::super::WorthQueryApplicationLiveSubscription<'application, Schema, Intent>,
        super::super::WorthQueryApplicationLiveOpenRequestDenial,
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
        let application = self.application;
        let scope = self.scope;
        application
            .with_application_advancement(scope, |phase| {
                self.subscribe_in_advancement(&phase, live_limits)
            })
            .map_err(super::super::WorthQueryApplicationLiveOpenRequestDenial::ExecutionRequest)?
    }

    /// Open under an existing, funded caller advancement.
    pub fn subscribe_in_advancement(
        self,
        phase: &AdvancementPhase<'_>,
        live_limits: super::super::WorthQueryApplicationLiveLimits,
    ) -> Result<
        super::super::WorthQueryApplicationLiveSubscription<'application, Schema, Intent>,
        super::super::WorthQueryApplicationLiveOpenRequestDenial,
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
        let application = self.application;
        let branch = self.branch;
        let LiveAdmission {
            selected,
            binding,
            principal,
            scope,
            parameters,
            controls,
            ..
        } = self.admit_live(
            phase,
            live_limits,
            |intent| {
                intent
                    .prepare_parameters()
                    .map_err(WorthQueryApplicationLiveOpenRequestDenial::InputPreparation)
            },
            QueryGovernance::<Schema, (), (), ()>::Ordinary,
            |_, _, _| Ok(()),
        )?;
        let lease = selected
            .open_application_query_live::<
                <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
                <<Intent::Binding as ApplicationQueryBinding<Schema>>::ParameterBinding as ApplicationStructuredValueBinding>::Value,
                <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::Principal,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
                <<Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding as worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding<Schema>>::Scope,
                Intent::Target,
                Intent::LiveCause,
            >(phase, binding.into_query(), &principal, scope, parameters, controls)
            .map_err(super::super::WorthQueryApplicationLiveOpenRequestDenial::Open)?;
        Ok(super::super::WorthQueryApplicationLiveSubscription::new(
            application,
            branch,
            lease,
        ))
    }
}

use crate::application_entry::{
    WorthQueryApplicationLiveLimits, WorthQueryApplicationLiveSubscription,
};
use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_schema::{ApplicationOperationMarkerIdentity, ApplicationOperationRef},
};
use worth_query_execution::facade::primary_graph::WorthQueryApprovedElevation;

type Binding<Schema, Intent> =
    <Intent as worth_query_declaration::facade::application_query::ApplicationQueryIntent<
        Schema,
    >>::Binding;
type Query<Schema, Intent> = <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Query;
type QueryResult<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Scope<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding as worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding<Schema>>::Scope;

impl<'application, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, '_, '_, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationLiveQueryIntent<Schema>,
    <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            Schema,
            <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
    QueryResult<Schema, Intent>: WorthQueryApplicationProjection<Schema, Query<Schema, Intent>>,
{
    pub fn subscribe_approved<Capability, Operation, Input>(
        self,
        approved: &WorthQueryApprovedElevation,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
        live_limits: WorthQueryApplicationLiveLimits,
    ) -> Result<
        WorthQueryApplicationLiveSubscription<'application, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        let application = self.application;
        let request_scope = self.scope;
        application.with_application_advancement(request_scope, |phase| {
        let phase = &phase;
        let governance = QueryGovernance::ApprovedElevation { approved, capability, operation, input };

        let application = self.application;
        let branch = self.branch;
        let request = self.scope;
        let LiveAdmission { selected, binding, principal, scope, parameters, controls, authority: capability_access } =
            self.admit_live(phase, live_limits, |intent| intent.prepare_parameters().map_err(WorthQueryApplicationLiveOpenRequestDenial::InputPreparation), governance, |installed, selected, principal| installed.expect("governed live query requires capability").admit(selected, phase, principal, request))?;
        let lease = selected
            .open_governed_application_query_live::<
                <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
                <<Intent::Binding as ApplicationQueryBinding<Schema>>::ParameterBinding as ApplicationStructuredValueBinding>::Value,
                <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::Principal,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
                Scope<Schema, Intent>,
                Intent::Target,
                Intent::LiveCause,
                Capability,
                Operation,
                Input,
            >(phase,
                binding.into_query(),
                &principal,
                scope,
                capability_access,
                parameters,
                controls,
            )
            .map_err(WorthQueryApplicationLiveOpenRequestDenial::Open)?;
        Ok(WorthQueryApplicationLiveSubscription::new(
            application,
            branch,
            lease,
        ))

        }).map_err(WorthQueryApplicationLiveOpenRequestDenial::ExecutionRequest)?
    }
}
