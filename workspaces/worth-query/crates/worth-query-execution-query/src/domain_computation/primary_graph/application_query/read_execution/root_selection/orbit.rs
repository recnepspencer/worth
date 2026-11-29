//! A complete single orbit retains Native anchor-forward order without path unions.
use super::super::interruption::NativeReadInterruption;
use super::path_union::traversal_denial;
use super::*;
use crate::domain_computation::primary_graph::{
    aggregate_observation::AggregateQuery,
    application_query::observed_source::DeclaredOrbitSelection,
    structural_walk::{StructuralWalkDependencies, StructuralWalkObservation},
    WorthQueryPrimaryGraphLayout,
};
use std::{collections::BTreeMap, sync::Arc};
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    runtime::RelationalPinnedRead, transactions::RelationalExecutionDenialCause as Cause,
};

pub fn select(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalPinnedRead,
    graph: &WorthQueryPrimaryGraphLayout,
    plan: &ReadPlan<'_>,
    work: &mut RootSelectionWork<'_>,
) -> Result<BoundedRootSelection, WorthQueryApplicationReadExecutionDenial> {
    let meaning = plan
        .contract
        .orbit()
        .expect("the selected mode is an orbit");
    // Disclosure of identity, length and all ordered membership is one slot.
    // An omission refuses before any Native aggregate selection takes place.
    if !plan.governance.is_disclosed(&meaning.slot_key()) {
        return Err(read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::ProjectionUnavailable,
            meaning.output_name(),
        ));
    }
    let relation = graph
        .relation(meaning.relation())
        .ok_or_else(|| traversal_denial(meaning.relation()))?;
    if !relation.orbit || relation.from != relation.to {
        return Err(traversal_denial(meaning.relation()));
    }
    let subject = meaning.relation();
    let interruption = NativeReadInterruption::new(work.interruption, subject);
    let control = || interruption.checkpoint();
    let result = execution.run_native_with_checkpoint(|context| {
        work.checkpoint(subject)?;
        let aggregate = super::aggregate::read(
            execution, runtime, work,
            AggregateQuery {
                allocation: None,
                subject,
                entity_kind: relation.from,
                selection: crate::domain_computation::primary_graph::aggregate_observation::AggregateSelection::OrbitRelation(relation.kind),
                member: plan.root,
                maximum_work: None,
                control: None,
            },
            &interruption,
        )?;
        let walk = StructuralWalkObservation::from_orbit(
            Arc::clone(&aggregate), execution, context, Some(&control),
        ).map_err(|cause| super::super::denial::relational_read_denial(cause, subject))?;
        let mut source = RootPathSourceBuilder::default();
        source.observe_entity(execution, plan.root)?;
        source.set_walks(
            StructuralWalkDependencies::append(None, &walk, execution, context)
                .map_err(|cause| super::super::denial::relational_read_denial(cause, subject))?,
        );
        source.set_orbit(DeclaredOrbitSelection {
            meaning: Arc::clone(meaning),
            aggregate: Arc::clone(&aggregate),
            binding: plan.binding.clone(),
        });
        let source = source.finish(execution)?;
        let count = walk.native().visits().len();
        let mut candidates = Vec::new();
        candidates.try_reserve_exact(count).map_err(|_| {
            super::super::denial::relational_read_denial(Cause::AllocationFailed, subject)
        })?;
        let mut sources = BTreeMap::new();
        for visit in walk.native().visits() {
            work.checkpoint(subject)?;
            StructuralWalkObservation::checkpoint(context)
                .map_err(|cause| super::super::denial::relational_read_denial(cause, subject))?;
            let entity = visit.entity.entity_id;
            candidates.push(entity);
            sources.insert(entity, Arc::clone(&source));
        }
        work.checkpoint(subject)?;
        Ok(BoundedRootSelection {
            candidates,
            selected_predicate_sources: Vec::new(),
            root_path_source: Some(sources),
            result_set_source: Some(source),
            ordering_comparisons: 0,
            examined_candidates: count,
            predicate_work_units: 0,
            work_units: work.work_units,
            predicate_index_generation: None,
            reads: work.reads,
            root_path_steps: None,
        })
    });
    // The outer execution handoff can itself refuse a nested callback stop.
    // Keep the first typed Query denial alive across that handoff.
    if let Some(stop) = interruption.denial() {
        return Err(stop);
    }
    work.checkpoint(subject)?;
    match result {
        Ok((value, _)) => value,
        Err(stop) => Err(super::super::denial::relational_read_denial(
            stop.into(),
            subject,
        )),
    }
}
