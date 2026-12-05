//! Instance admission for reads that can reveal a prerequisite's output values.
use super::{
    decision_traversal_denial, WorthQueryInvariantDecisionPlanDenial as Denial,
    WorthQueryInvariantDecisionPlanDenialKind as Kind,
};
use crate::ports::SourceQueryReaderPort;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;
use worth_relational::facade::identity::EntityId;

pub(in super::super) fn admit_entity<S>(
    access: Option<&dyn SourceQueryReaderPort<S>>,
    kind: &str,
    entity: EntityId,
) -> Result<(), Denial> {
    if access.is_some_and(|access| access.refuses_output_entity_read(kind, entity)) {
        return Err(Denial::new(Kind::UndeclaredDecisionTarget, kind));
    }
    Ok(())
}

pub(in super::super) fn admit_adjacency<S>(
    access: Option<&dyn SourceQueryReaderPort<S>>,
    anchor_kind: &str,
    anchor: EntityId,
    related_kind: &str,
) -> Result<(), WorthQueryInvariantProjectionTraversalDenial> {
    if access
        .is_some_and(|access| access.refuses_output_adjacency(anchor_kind, anchor, related_kind))
    {
        return Err(decision_traversal_denial(&Denial::new(
            Kind::UndeclaredDecisionTarget,
            related_kind,
        )));
    }
    Ok(())
}
