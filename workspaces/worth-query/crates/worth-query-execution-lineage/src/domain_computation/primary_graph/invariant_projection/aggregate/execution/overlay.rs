//! Lend Query's selected field overlay to Relational's bounded projection.
use super::{
    denial, native_denial, Kind, ValidatedAggregatePlan, WorthQueryInvariantAggregateDenial,
};
use crate::domain_computation::primary_graph::invariant_projection::WorthQueryApplicationInvariantProjectionReader;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_relational::facade::indexes::{
    IncomingRelationAggregate, IncomingRelationAggregateDenial as Native, IncomingRelationSumField,
    IncomingRelationSumScan,
};

pub(super) fn scan<Schema>(
    execution: &ExecutionRequest<'_, '_>,
    reader: &mut WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
    plan: &ValidatedAggregatePlan,
) -> Result<IncomingRelationAggregate, WorthQueryInvariantAggregateDenial> {
    let view = reader
        .native
        .projection(reader.snapshot)
        .ok_or_else(|| denial(Kind::InvalidScalar, plan.field_member()))?;
    let (result, work) = IncomingRelationSumScan {
        adjacency: &view,
        relation: plan.relation_kind(),
        target: plan.target(),
        maximum_work_units: reader.work_budget.remaining(),
    }
    .read(execution, |source| {
        reader
            .native
            .observe_field(
                execution,
                reader.snapshot,
                source,
                plan.source_kind(),
                plan.locator(),
                |observation| match observation.value() {
                    Some(AspectValue::Int64(value)) => IncomingRelationSumField::Signed(*value),
                    _ => IncomingRelationSumField::MissingScalar,
                },
            )
            .map(|value| value.unwrap_or(IncomingRelationSumField::MissingRecord))
    });
    if !reader.work_budget.consume(work.units) {
        return Err(denial(Kind::WorkBudgetExceeded, plan.relation_member()));
    }
    reader
        .work
        .record_aggregate_lookup(false, work.incoming_rows);
    reader
        .work
        .record_adjacencies(work.adjacency_lists, work.relation_records);
    reader.work.record_fields(work.field_records);
    if result == Err(Native::ProjectionWorkLimit) {
        reader.work_budget.mark_exceeded();
    }
    result.map_err(|cause| native_denial(plan, cause))
}
