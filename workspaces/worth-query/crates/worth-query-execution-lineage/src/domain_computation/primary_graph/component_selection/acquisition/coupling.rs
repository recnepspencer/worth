//! Lower the selected cohort's Native revision witness into Query source facts.
use super::*;
use {
    crate::domain_computation::primary_graph::source_facts::{
        SourceFactsAllocation, SourceFactsBuilder, WorthQueryObservedAdjacencyRevision,
    },
    worth_query_execution_contracts::facade::SourceFactReadDenial,
};

pub fn observe_coupling<Member>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    allocation: &Arc<SourceFactsAllocation>,
    aggregate: &AggregateObservation<Member>,
    context: &mut worth_execution::MapKernelContext<'_, '_>,
) -> Result<SourceFacts, SourceFactReadDenial> {
    let witness = aggregate
        .native()
        .touched_witness()
        .ok_or(SourceFactReadDenial::Unavailable)?;
    let mut facts = SourceFactsBuilder::default();
    facts.protect(execution, allocation)?;
    for &(member, _) in &witness.touched_entities {
        AggregateObservation::checkpoint(context).map_err(SourceFactReadDenial::Execution)?;
        facts
            .observe_entity(execution, member)
            .map_err(SourceFactReadDenial::Execution)?;
    }
    for &(anchor, direction, revision) in &witness.touched_adjacencies {
        AggregateObservation::checkpoint(context).map_err(SourceFactReadDenial::Execution)?;
        facts
            .record_adjacency(
                execution,
                WorthQueryObservedAdjacencyRevision {
                    anchor,
                    relation_kind: revision.relation_kind,
                    direction,
                    native_revision: revision.revision,
                    comparison_work_limit: 1,
                    endpoints: Vec::new(),
                },
            )
            .map_err(SourceFactReadDenial::Execution)?;
    }
    facts
        .finish(execution)
        .map_err(SourceFactReadDenial::Execution)
}
