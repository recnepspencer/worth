use super::live_admission::LiveAdmission;
use crate::application_entry::query::governance::QueryGovernance;

use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeBinding,
        ApplicationQueryScopeResolution,
    },
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationOperationRef, ApplicationSchema,
        ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase as AdvancementPhase;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationProjection, WorthQueryApprovedElevation,
};

use super::WorthQueryApplicationQueryRequest;
use crate::application_entry::{
    WorthQueryApplicationLiveLimits, WorthQueryApplicationLiveOpenRequestDenial,
    WorthQueryApplicationWholeResultLiveSubscription,
};

type Binding<Schema, Intent> = <Intent as ApplicationQueryIntent<Schema>>::Binding;
type Query<Schema, Intent> = <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Query;
type Parameters<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ParameterBinding as ApplicationStructuredValueBinding>::Value;
type QueryResult<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Principal<Schema, Intent> =
    <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Principal;
type PrincipalIdentity<Schema, Intent> =
    <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity;
type Scope<Schema, Intent> =
    <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Scope;

impl<'application, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, '_, '_, Schema, Intent>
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
    pub fn subscribe_whole_result(
        self,
        live_limits: WorthQueryApplicationLiveLimits,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveSubscription<'application, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    > {
        let application = self.application;
        let scope = self.scope;
        application
            .with_application_advancement(scope, |phase| {
                self.subscribe_whole_result_in_advancement(&phase, live_limits)
            })
            .map_err(WorthQueryApplicationLiveOpenRequestDenial::ExecutionRequest)?
    }

    pub fn subscribe_whole_result_in_advancement(
        self,
        phase: &AdvancementPhase<'_>,
        live_limits: WorthQueryApplicationLiveLimits,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveSubscription<'application, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    > {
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
            |intent| Ok(intent.parameters()),
            QueryGovernance::<Schema, (), (), ()>::Ordinary,
            |_, _, _| Ok(()),
        )?;
        let lease = selected
            .open_application_query_live_whole_result::<
                Query<Schema, Intent>,
                Parameters<Schema, Intent>,
                QueryResult<Schema, Intent>,
                Principal<Schema, Intent>,
                PrincipalIdentity<Schema, Intent>,
                Scope<Schema, Intent>,
            >(phase, binding.into_query(), &principal, scope, parameters, controls)
            .map_err(WorthQueryApplicationLiveOpenRequestDenial::Open)?;
        Ok(WorthQueryApplicationWholeResultLiveSubscription::new(
            application,
            branch,
            lease,
        ))
    }

    pub fn subscribe_whole_result_governed<Capability, Operation, Input>(
        self,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
        live_limits: WorthQueryApplicationLiveLimits,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveSubscription<'application, Schema, Intent>,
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
        application
            .with_application_advancement(request_scope, |phase| {
                self.open_whole_result_governed_in_advancement(
                    &phase,
                    QueryGovernance::Capability {
                        capability,
                        operation,
                        input,
                    },
                    live_limits,
                )
            })
            .map_err(WorthQueryApplicationLiveOpenRequestDenial::ExecutionRequest)?
    }

    pub fn subscribe_whole_result_governed_in_advancement<Capability, Operation, Input>(
        self,
        phase: &AdvancementPhase<'_>,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
        live_limits: WorthQueryApplicationLiveLimits,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveSubscription<'application, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.open_whole_result_governed_in_advancement(
            phase,
            QueryGovernance::Capability {
                capability,
                operation,
                input,
            },
            live_limits,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn subscribe_whole_result_approved_in_advancement<Capability, Operation, Input>(
        self,
        phase: &AdvancementPhase<'_>,
        approved: &WorthQueryApprovedElevation,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
        live_limits: WorthQueryApplicationLiveLimits,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveSubscription<'application, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        self.open_whole_result_governed_in_advancement(
            phase,
            QueryGovernance::ApprovedElevation {
                approved,
                capability,
                operation,
                input,
            },
            live_limits,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn open_whole_result_governed_in_advancement<Capability, Operation, Input>(
        self,
        phase: &AdvancementPhase<'_>,
        governance: QueryGovernance<'_, Schema, Capability, Operation, Input>,
        live_limits: WorthQueryApplicationLiveLimits,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveSubscription<'application, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        let application = self.application;
        let branch = self.branch;
        let request = self.scope;
        let LiveAdmission {
            selected,
            binding,
            principal,
            scope,
            parameters,
            controls,
            authority: capability_access,
        } = self.admit_live(
            phase,
            live_limits,
            |intent| Ok(intent.parameters()),
            governance,
            |installed, selected, principal| {
                installed
                    .expect("governed live query requires capability")
                    .admit(selected, phase, principal, request)
            },
        )?;
        let lease = selected
            .open_governed_application_query_live_whole_result::<
                Query<Schema, Intent>,
                Parameters<Schema, Intent>,
                QueryResult<Schema, Intent>,
                Principal<Schema, Intent>,
                PrincipalIdentity<Schema, Intent>,
                Scope<Schema, Intent>,
                Capability,
                Operation,
                Input,
            >(
                phase,
                binding.into_query(),
                &principal,
                scope,
                capability_access,
                parameters,
                controls,
            )
            .map_err(WorthQueryApplicationLiveOpenRequestDenial::Open)?;
        Ok(WorthQueryApplicationWholeResultLiveSubscription::new(
            application,
            branch,
            lease,
        ))
    }
}
