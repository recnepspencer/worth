//! Host-declared coupled output families for single-commit atomic settlement.
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_program::{
        ApplicationConnectionShape, ApplicationFixedOutputRoot, ApplicationOutputGraphShape,
        ApplicationProgramConnectionOrder, WorthQueryApplicationRequiredOutputConnection,
        WorthQueryProducerOutputFamily,
    },
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::{
        fragment::RecordSelection, ApplicationReadableScalarValueBinding, ApplicationSchema,
    },
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_query::facade::{
    ports::ApplicationRuntimeCoreInternalPort as _,
    primary_graph::application_contribution::producer::synchronous_outputs::{
        CapturedSynchronousOutputs, SynchronousOutputEdges,
    },
};
use worth_relational::facade::identity::EntityId;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::recompute::WorthQueryRecomputedFamily;
use super::super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::application_contribution::WorthQueryApplicationOutputDemand;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

type CaptureDemand = Arc<
    dyn Fn(
            &ExecutionRequest<'_, '_>,
            &AspectValue,
            &ApplicationProgramConnectionOrder,
        ) -> Option<CapturedSynchronousOutputs>
        + Send
        + Sync,
>;

/// One declared output family that a branch settlement can couple into its own
/// composite commit.
#[derive(Clone)]
pub struct WorthQuerySettlementCoupledFamily {
    family: WorthQueryRecomputedFamily,
    capture: CaptureDemand,
}

impl WorthQuerySettlementCoupledFamily {
    pub fn of<S, Root, Demand, Key>(key: Key, demand: fn(Key::Value) -> Demand) -> Self
    where
        S: ApplicationSchema,
        Key: RecordSelection,
        Root: ApplicationOutputGraphShape<S> + ApplicationFixedOutputRoot,
        <<Root as ApplicationOutputGraphShape<S>>::RootConnection as ApplicationConnectionShape<S>>::Binding:
            WorthQueryApplicationRequiredOutputConnection<S, Demand = Demand>,
        Demand: WorthQueryApplicationOutputDemand<S> + Clone + Send,
        Root::Dependents: SynchronousOutputEdges<S, Demand> + 'static,
        <<Demand::OutputFamily as WorthQueryProducerOutputFamily<S>>::Source as ApplicationQueryBinding<S>>::Input:
            ApplicationQueryIntent<
                S,
                Binding = <Demand::OutputFamily as WorthQueryProducerOutputFamily<S>>::Source,
            >,
        <<Demand::OutputFamily as WorthQueryProducerOutputFamily<S>>::Source as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <<Demand::OutputFamily as WorthQueryProducerOutputFamily<S>>::Source as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
{
        type RootConn<S, R> =
            <<R as ApplicationOutputGraphShape<S>>::RootConnection as ApplicationConnectionShape<
                S,
            >>::Binding;
        let name = <Demand::OutputFamily as WorthQueryProducerOutputFamily<S>>::IDENTITY;
        let connection =
            <RootConn<S, Root> as WorthQueryApplicationRequiredOutputConnection<S>>::IDENTITY;
        let capture: CaptureDemand = Arc::new(move |execution, stored, order| {
            let decoded =
                <Key::Binding as ApplicationReadableScalarValueBinding>::decode(stored).ok()?;
            Some(CapturedSynchronousOutputs::fixed::<
                S,
                Demand,
                Root::Dependents,
            >(
                execution,
                connection,
                demand(decoded),
                Root::RootConnection::declaration(),
                order,
            ))
        });
        Self {
            family: WorthQueryRecomputedFamily::of(name, key),
            capture,
        }
    }

    pub(super) const fn family(&self) -> &WorthQueryRecomputedFamily {
        &self.family
    }

    pub(super) fn capture(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        key: &AspectValue,
        order: &ApplicationProgramConnectionOrder,
    ) -> Option<CapturedSynchronousOutputs> {
        (self.capture)(execution, key, order)
    }
}

/// Caller principal and declared output families for an atomic coupled settlement.
pub struct WorthQuerySettlementCouplingContext<'a, Schema: ApplicationSchema> {
    pub principal: &'a WorthQueryAuthenticatedExternalPrincipal<Schema>,
    pub families: &'a [WorthQuerySettlementCoupledFamily],
}

/// One derived output recomputed atomically inside a branch settlement commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQuerySettledOutput {
    pub family: &'static str,
    pub source: EntityId,
    pub key: AspectValue,
}

/// Resume any pending settlement publication cutover on `target`, flushing
/// durable accepted-output records and returning deferred wakes to fire after
/// the branch lane and lifecycle turn are released.
pub fn resume_pending_settlement<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
) -> Result<BridgeLivePublicationWakes, Denial> {
    let provider = application.inner.runtime.primary_provider_ref();
    let lane = provider.application_branch_commit_lane(target);
    let coordination = lane.enter();
    provider
        .resume_pending_on_branch(execution, target, &coordination)
        .map_err(|_| Denial::Unsettled)?;
    let _ = application.inner.flush_pending_coupled_outputs(execution);
    Ok(coordination.take_deferred_publication_wakes())
}
