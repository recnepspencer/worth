//! Project the actual incoming edge and retain the field revision from that pin.
use super::super::*;
use crate::domain_computation::primary_graph::application_attempt::fact::{
    relation_field::RelationFieldRevision, WorthQueryApplicationObservedRelation,
};
use crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout;
use worth_execution::{ExecutionRequest, MapKernelStop};
use worth_foundational::facade::{AspectValue, ContractValidatedAspectValueView};
use worth_query_declaration::facade::application_query::ApplicationQueryResultTraversalDirection as Direction;
use worth_relational::facade::{
    identity::KindId,
    runtime::{RelationalBorrowedRecordReadDenial, VisibilityProjectionView},
    storage::RecordLifecycleState,
    transactions::RelationalExecutionDenialCause as Cause,
};

type Denial = WorthQueryApplicationReadExecutionDenial;

pub(super) fn attach(
    execution: &ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    graph: &WorthQueryPrimaryGraphLayout,
    contract: &WorthQueryInstalledGraphReadContract,
    governance: &WorthQueryApplicationQueryGovernance,
    relation: &WorthQueryInstalledGraphRelation,
    kind: KindId,
    rows: &mut [WorthQueryApplicationProjectionNode],
    targets: &[super::super::relation_occurrence::RelationProjectionTarget],
    (parents, counts): (&[WorthQueryApplicationProjectionNode], &[usize]),
    work: &mut ResultTreeWork<'_, '_, '_>,
) -> Result<(), Denial> {
    for field in contract.projections().iter().filter(|field| {
        field.is_relation_field()
            && field.parent_path() == relation.result_path()
            && governance
                .admit_disclosed_projection(
                    field.slot_key_identity().as_ref(),
                    (field.entity(), field.aspect(), field.field()),
                    field.field_key(),
                )
                .is_some()
    }) {
        let subject = field.result_path();
        let locator = graph
            .relation_field_locator(field.entity(), field.aspect(), field.field())
            .ok_or_else(|| projection_denial(subject))?;
        work.charge_projection(0, rows.len(), subject)?;
        let anchors = parents
            .iter()
            .zip(counts)
            .flat_map(|(parent, count)| std::iter::repeat_n(parent.entity_id(), *count));
        for ((row, target), anchor) in rows.iter_mut().zip(targets).zip(anchors) {
            work.checkpoint(subject)?;
            let (from, to) = match relation.direction() {
                Direction::Forward => (anchor, target.entity),
                Direction::Reverse => (target.entity, anchor),
            };
            let edge = WorthQueryApplicationObservedRelation {
                relation_id: target.relation,
                from,
                to,
            };
            let value = read_value(execution, view, kind, edge, field, work)?;
            let revision = view
                .relation_field_revision(execution, target.relation, locator)
                .map_err(|cause| super::super::super::relational_read_denial(cause, subject))?;
            super::super::read_witnesses::retain_relation_field(
                RelationFieldRevision {
                    kind,
                    edge,
                    locator: locator.clone(),
                    revision,
                },
                work,
            )?;
            row.push_relation_field(WorthQueryApplicationProjectedField::new(field, value));
        }
    }
    Ok(())
}

fn read_value(
    execution: &ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    kind: KindId,
    edge: WorthQueryApplicationObservedRelation,
    field: &WorthQueryInstalledGraphProjection,
    work: &mut ResultTreeWork<'_, '_, '_>,
) -> Result<AspectValue, Denial> {
    let subject = field.result_path();
    let stop = |cause: Cause| super::super::super::relational_read_denial(cause, subject);
    let units = view
        .exact_relation_state_read_work_bound()
        .ok_or_else(|| projection_denial(subject))?;
    let (value, _) = execution
        .run_native_with_checkpoint(|control| {
            if control.has_accounting() {
                control.checkpoint(units)?;
            } else {
                control.poll()?;
            }
            Ok::<_, MapKernelStop>(view.read_exact_relation_state(
                execution,
                edge.relation_id,
                |record, state| {
                    if record.kind_id != kind
                        || record.relation_id != edge.relation_id
                        || record.lifecycle != RecordLifecycleState::Live
                        || record.source != edge.from
                        || record.target != edge.to
                    {
                        return Err(projection_denial(subject));
                    }
                    let aspect = state
                        .and_then(|state| state.get(field.aspect_key()))
                        .ok_or_else(|| projection_denial(subject))?;
                    let ContractValidatedAspectValueView::Struct(values) = aspect.view() else {
                        return Err(projection_denial(subject));
                    };
                    let value = values
                        .get(field.field_key())
                        .ok_or_else(|| projection_denial(subject))?;
                    if value.value_family() != field.scalar_family()
                        || matches!(value, AspectValue::ContentRef(_))
                    {
                        return Err(projection_denial(subject));
                    }
                    work.charge_window_bytes(
                        size_of::<WorthQueryApplicationProjectedField>()
                            .saturating_add(value.owned_retained_bytes()),
                        subject,
                    )?;
                    work.material_slots::<WorthQueryApplicationProjectedField>(1)?;
                    work.material_field(field.slot_type(), value)?;
                    Ok(value.clone())
                },
            ))
        })
        .map_err(|cause| stop(cause.into()))?;
    value
        .map_err(|cause| stop(cause.into()))?
        .map_err(|cause| match cause {
            RelationalBorrowedRecordReadDenial::Execution(cause) => stop(cause),
            RelationalBorrowedRecordReadDenial::ExactBasisRequired => projection_denial(subject),
        })?
        .ok_or_else(|| projection_denial(subject))?
}
