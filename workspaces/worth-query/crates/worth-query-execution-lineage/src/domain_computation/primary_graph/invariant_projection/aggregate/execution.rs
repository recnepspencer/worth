//! Select the installed snapshot index or evaluate an exact applied read overlay.
mod overlay;

use super::validated_plan::ValidatedAggregatePlan;
use super::{
    denial, WorthQueryInvariantAggregate, WorthQueryInvariantAggregateDenial,
    WorthQueryInvariantAggregateDenialKind as Kind,
};
use crate::domain_computation::primary_graph::invariant_projection::WorthQueryApplicationInvariantProjectionReader;
use worth_query_installation::facade::{ApplicationSchema, ApplicationSignedAggregateValueBinding};
use worth_relational::facade::indexes::IncomingRelationAggregateDenial as Native;

pub fn execute<Schema, Binding>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    reader: &mut WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
    plan: ValidatedAggregatePlan,
) -> Result<WorthQueryInvariantAggregate<Binding::Value>, WorthQueryInvariantAggregateDenial>
where
    Schema: ApplicationSchema,
    Binding: ApplicationSignedAggregateValueBinding,
{
    if !reader.work_budget.consume(1) {
        reader.native.untracked();
        return Err(denial(Kind::WorkBudgetExceeded, plan.relation_member()));
    }
    let selected = plan.index().map_or(Err(Native::IndexUnavailable), |index| {
        reader.native.incoming_aggregate(
            execution,
            reader.snapshot,
            index,
            plan.relation_kind(),
            plan.target(),
        )
    });
    let aggregate = match selected {
        Err(Native::IndexUnavailable) => overlay::scan(execution, reader, &plan)?,
        result => {
            reader.work.record_aggregate_lookup(true, 0);
            result.map_err(|cause| {
                reader.native.untracked();
                native_denial(&plan, cause)
            })?
        }
    };
    let value = Binding::decode_aggregate(aggregate.value)
        .map_err(|_| denial(Kind::InvalidScalar, plan.field_member()))?;
    reader.realized_scope.record(plan.target());
    Ok(WorthQueryInvariantAggregate {
        value,
        source_count: aggregate.source_count,
    })
}

pub(super) fn native_denial(
    plan: &ValidatedAggregatePlan,
    cause: Native,
) -> WorthQueryInvariantAggregateDenial {
    let (kind, member) = match cause {
        Native::AmbiguousSourceRelation => (Kind::AmbiguousSourceRelation, plan.relation_member()),
        Native::ArithmeticOverflow => (Kind::ArithmeticOverflow, plan.field_member()),
        Native::SourceCountOverflow => (Kind::SourceCountOverflow, plan.relation_member()),
        Native::ProjectionWorkLimit => (Kind::WorkBudgetExceeded, plan.relation_member()),
        Native::InvalidScalar | Native::SnapshotUnavailable | Native::IndexUnavailable => {
            (Kind::InvalidScalar, plan.field_member())
        }
        Native::Execution(cause) => (
            Kind::ReadExecution(crate::facade::primary_graph::relational_execution_kind(
                cause, None,
            )),
            plan.relation_member(),
        ),
    };
    denial(kind, member)
}
