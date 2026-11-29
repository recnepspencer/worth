//! Reobserve one admitted relation payload coordinate at the selected basis.
use super::super::super::fact::relation_field::{RelationFieldRead, RelationFieldRevision};
use super::*;
use worth_execution::ExecutionRequest;

pub(super) fn observe(
    execution: &ExecutionRequest<'_, '_>,
    basis: Basis<'_>,
    layout: &WorthQueryPrimaryGraphLayout,
    read: &RelationFieldRead,
) -> Result<WorthQueryApplicationObservedFact, WorthQueryApplicationAttemptDenial> {
    let kind = layout
        .relation(&read.relation)
        .ok_or_else(|| {
            denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredDecisionRead,
                &read.relation,
            )
        })?
        .kind;
    let absent = || {
        denial(
            WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact,
            &read.relation,
        )
    };
    let view = basis.projection().ok_or_else(absent)?;
    let observed = RelationFieldRevision::observe(execution, &view, kind, read.edge, &read.locator)
        .map_err(|cause| {
            WorthQueryApplicationAttemptDenial::relational_read_stopped(cause, &read.relation)
        })?
        .ok_or_else(absent)?;
    Ok(WorthQueryApplicationObservedFact::RelationFieldRevision(
        observed,
    ))
}
