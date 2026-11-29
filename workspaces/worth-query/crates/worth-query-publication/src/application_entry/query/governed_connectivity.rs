use super::governance::QueryGovernance;
use super::super::WorthQueryGovernedReadAccess;
use super::*;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::ApplicationQueryScopeBinding,
    application_schema::ApplicationOperationMarkerIdentity,
};
use worth_query_execution::facade::graph_inspection::{
    ConnectivityInspectionBudget, SelectedConnectivityRequest, WorthQueryConnectivityRead,
};

type Binding<S, I> = <I as ApplicationQueryIntent<S>>::Binding;
type Marker<S, I> = <Binding<S, I> as ApplicationQueryBinding<S>>::Query;
type Scope<S, I> = <Binding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding;
type Row<S, I> = <<Binding<S, I> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

impl<Schema, Intent> WorthQueryApplicationQueryRequest<'_, '_, '_, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    Scope<Schema, Intent>: ApplicationQueryScopeResolution<
        Schema,
        <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
    >,
    Row<Schema, Intent>: WorthQueryApplicationProjection<Schema, Marker<Schema, Intent>>,
{
    pub fn inspect_connectivity_in_advancement<Capability, Operation, Input>(
        self,
        phase: &AdvancementPhase<'_>,
        read: WorthQueryGovernedReadAccess<Schema, Capability, Operation, Input>,
        relation_slot: &str,
        selection: SelectedConnectivityRequest,
        budget: ConnectivityInspectionBudget,
    ) -> Result<
        WorthQueryConnectivityRead<Marker<Schema, Intent>>,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<
                Schema,
                Capability,
                Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
            > + Clone
            + 'static,
    {
        self.with_admitted_governed_query(
            phase,
            QueryGovernance::Capability {
                capability: read.capability(),
                operation: read.operation(),
                input: read.input(),
            },
            |application, _, _, plan| {
                application
                    .execute_application_connectivity(phase, plan, relation_slot, selection, budget)
                    .map_err(WorthQueryApplicationRequestQueryDenial::Execution)
            },
        )
    }
}
