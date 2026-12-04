//! Pin immutable native custody at the runtime borrowing boundary.
use super::*;
pub fn pin_runtime_read(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    plan: &read_plan::ReadPlan<'_>,
    additional_indexes: &[worth_relational::facade::indexes::DerivedIndexId],
    additional_denial: WorthQueryApplicationReadExecutionDenialKind,
    scope_pin: Option<&worth_relational::facade::runtime::RelationalPinnedRead>,
) -> Result<
    worth_relational::facade::runtime::RelationalPinnedRead,
    WorthQueryApplicationReadExecutionDenial,
> {
    let indexes = root_selection::relation_field_indexes(graph, plan.contract)
        .chain(additional_indexes.iter().copied())
        .collect::<Vec<_>>();
    let truth = runtime.read_truth();
    let admitted = match scope_pin {
        Some(pin) if pin.snapshot() == plan.snapshot => {
            truth.continue_snapshot_read(pin, &indexes, execution)
        }
        Some(_) | None => truth.pin_read_capability(plan.snapshot, &indexes, execution),
    };
    admitted.map_err(|denial| {
        use worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial as Pin;
        match denial {
            Pin::Request(stop) => denial::relational_read_denial(stop, plan.name),
            Pin::IndexNotInstalled(_) => read_execution_denial(additional_denial, plan.name),
            Pin::SnapshotUnavailable => plan.snapshot_unavailable_denial(),
        }
    })
}
