//! Output demand admission under a single Session READ and execution lease.

use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::{ApplicationSchema, ApplicationStructuredValueBinding},
};
use worth_query_execution::facade::{
    application_contribution::{WorthQueryApplicationOutputDemand, WorthQueryProducerOutputFamily},
    primary_graph::{WorthQueryApplicationProjection, WorthQueryOutputDemandDenial},
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationOutputDemandDenial, WorthQueryApplicationOutputDemandHandle,
    WorthQueryOutputDemandControls,
};

use super::SessionCompute;

type Family<S, Demand> = <Demand as WorthQueryApplicationOutputDemand<S>>::OutputFamily;
type Source<S, Demand> = <Family<S, Demand> as WorthQueryProducerOutputFamily<S>>::Source;
type SourceValue<S, Demand> = <<Source<S, Demand> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

impl<'home, Schema: ApplicationSchema + 'static, Program>
    SessionCompute<'_, 'home, Schema, Program>
{
    /// Retain an installed output demand from a freshly disclosed source read.
    pub fn demand<Demand>(
        &self,
        demand: Demand,
        controls: WorthQueryOutputDemandControls,
    ) -> Result<
        WorthQueryApplicationOutputDemandHandle<'home, Schema, Demand>,
        WorthQueryApplicationOutputDemandDenial,
    >
    where
        Demand: WorthQueryApplicationOutputDemand<Schema>,
        SourceValue<Schema, Demand>: WorthQueryApplicationProjection<
                Schema,
                <Source<Schema, Demand> as ApplicationQueryBinding<Schema>>::Query,
            > + Clone,
        <Source<Schema, Demand> as ApplicationQueryBinding<Schema>>::Input:
            ApplicationQueryIntent<Schema, Binding = Source<Schema, Demand>>,
        <Source<Schema, Demand> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Source<Schema, Demand> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let session = self.session;
        let scope = session.fresh_scope();
        let principal = session.call_principal();
        let request = session.request_as(&principal, &scope);
        let admission = |cause| {
            WorthQueryApplicationOutputDemandDenial::Demand(
                WorthQueryOutputDemandDenial::request_admission(cause),
            )
        };
        let lease = session.open_lease(&scope).map_err(admission)?;
        session
            .home
            .graph_runtime()
            .with_funded_application_completion(
                &scope,
                ExecutionAllocationPolicy::Execution(&lease),
                |phase| {
                    request
                        .demand(demand)
                        .controls(controls)
                        .start_in_advancement(&phase)
                },
            )
            .map_err(admission)?
    }
}
