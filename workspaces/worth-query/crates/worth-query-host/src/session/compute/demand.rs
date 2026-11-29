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
    WorthQueryApplicationOutputDemandContinuation, WorthQueryApplicationOutputDemandDenial,
    WorthQueryApplicationOutputDemandHandle, WorthQueryApplicationOutputDemandProgress,
    WorthQueryOutputDemandControls,
};

use super::SessionCompute;

type Family<S, Demand> = <Demand as WorthQueryApplicationOutputDemand<S>>::OutputFamily;
type Source<S, Demand> = <Family<S, Demand> as WorthQueryProducerOutputFamily<S>>::Source;
type SourceValue<S, Demand> = <<Source<S, Demand> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type SourceQuery<S, Demand> = <Source<S, Demand> as ApplicationQueryBinding<S>>::Query;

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

    /// Advance one step of an owned demand using this Session's fresh authority
    /// and budget. The caller keeps the demand through request interruption.
    pub fn advance_demand<Demand>(
        &self,
        demand: &mut WorthQueryApplicationOutputDemandContinuation<Schema, Demand>,
    ) -> Result<
        WorthQueryApplicationOutputDemandProgress<SourceQuery<Schema, Demand>>,
        WorthQueryApplicationOutputDemandDenial,
    >
    where
        Demand: WorthQueryApplicationOutputDemand<Schema>,
        SourceValue<Schema, Demand>:
            WorthQueryApplicationProjection<Schema, SourceQuery<Schema, Demand>> + Clone + 'static,
        SourceQuery<Schema, Demand>: 'static,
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
        session
            .with_funded_advancement(&scope, |phase| {
                demand.advance_in_advancement(&phase, session.home.graph_runtime(), &request)
            })
            .map_err(|cause| {
                WorthQueryApplicationOutputDemandDenial::Demand(
                    WorthQueryOutputDemandDenial::request_admission(cause),
                )
            })?
    }
}
