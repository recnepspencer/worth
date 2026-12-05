//! A candidate read reborrows the actual observation and original request each time.
mod projection;
use super::{
    index_fold::{
        AdmittedOrderedIndexFold, IndexRootWitness, IndexRows, WorthQueryManagedIndexFold,
    },
    invocation::decoded_provider,
    source::service::ManagedSourceRoot,
    WorthQueryManagedIndexProbeValue,
};
use crate::domain_computation::primary_graph::application_query::{
    disclosure::WorthQueryApplicationQueryGovernance, WorthQueryApplicationProjection,
    WorthQueryApplicationProjectionRow,
};
use worth_query_declaration::facade::{
    application_query::{ApplicationManagedIndexBinding, ApplicationQueryBinding},
    application_schema::{ApplicationScalarValueBinding, ApplicationSchema},
};
use worth_relational::facade::runtime::{
    ManagedIndexSourcePreparationDenial as NativeDenial, ManagedIndexSourceRead,
};

pub use worth_query_execution_lineage::facade::primary_graph::application_query::managed_index::invariant_read::{
    ManagedSourceValue, ReadPosture, WorthQueryManagedIndexInvariantDenial,
};

pub fn fold<S, I>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    source: &ManagedIndexSourceRead<'_>,
    posture: ReadPosture,
    rows: &IndexRows<'_, S, I>,
) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryManagedIndexInvariantDenial>
where
    S: ApplicationSchema,
    I: WorthQueryManagedIndexFold<S>,
{
    let budget = source.read_budget();
    witness::<S, I>(source, posture)?
        .fold(execution, Some(&budget), rows)
        .map_err(WorthQueryManagedIndexInvariantDenial::Provider)
}

/// The prepared root of the same applied invariant invocation on one side.
fn witness<'source, S, I>(
    source: &'source ManagedIndexSourceRead<'_>,
    posture: ReadPosture,
) -> Result<IndexRootWitness<'source, S, I>, NativeDenial>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    IndexRootWitness::admit(match posture {
        ReadPosture::Committed => source.committed_root()?,
        ReadPosture::Proposed => source.proposed_root()?,
    })
    .ok_or(NativeDenial::ForeignSource)
}

pub fn query<S, I, Hit>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    source: &ManagedIndexSourceRead<'_>,
    program: &worth_relational::facade::runtime::ManagedIndexSourceProgram,
    posture: ReadPosture,
    match_posture: worth_query_declaration::facade::application_query::ApplicationManagedIndexMatchPosture,
    probe: &WorthQueryManagedIndexProbeValue<S, I>,
    receive: &mut dyn FnMut(
        worth_relational::facade::identity::EntityId,
        ManagedSourceValue<S, I>,
        worth_relational::facade::runtime::CustomInvariantReadBudget<'_>,
    ) -> Result<Hit, WorthQueryManagedIndexInvariantDenial>,
) -> Result<Vec<Hit>, WorthQueryManagedIndexInvariantDenial>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    ManagedSourceValue<S, I>:
        WorthQueryApplicationProjection<S, <I::SourceBinding as ApplicationQueryBinding<S>>::Query>,
{
    use WorthQueryManagedIndexInvariantDenial as Denial;
    let root = witness::<S, I>(source, posture)?.root();
    let rows = match posture {
        ReadPosture::Committed => source.committed()?,
        ReadPosture::Proposed => source.proposed(),
    };
    let budget = source.read_budget();
    let probe = I::ProbeBinding::encode(probe).map_err(Denial::Probe)?;
    let frame = crate::domain_computation::primary_graph::access_strategy::coverage::CoverageFrame::invariant(
        root.rows.view(&root.bindings, Some(&budget)), &root.nodes, root, &probe, source, posture, match_posture,
    );
    let selection = root
        .adapter
        .candidates(execution, frame)
        .map_err(Denial::Provider)?;
    let selected = super::invocation::controlled(execution, |control| {
        let control = control.under_source(&budget);
        selection.receive(frame, root.adapter.coverage_authority(), true, &control)
    })
    .map_err(Denial::Provider)?;
    projection::read::<S, I, Hit>(execution, source, program, root, &rows, selected, receive)
}
