//! Original causal meaning is bounded by the exact Native creation delta.
use super::*;
use crate::domain_computation::primary_graph::provider::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

impl WorthQueryPrimaryGraphProvider {
    pub fn original_aftermath_causality(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        publication: &super::super::OriginalPublication,
        owner: worth_foundational::facade::WorldOwnerCoordinate,
        outcome: crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcomeIdentity,
    ) -> Result<Option<WorthQueryCanonicalCorrectionFact>, WorthQueryAftermathCausalityReadDenial>
    {
        use crate::domain_computation::primary_graph::provider::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial::InconsistentCanonicalRelationships;
        execution
            .consult()
            .map_err(|cause| aftermath_read_stop(cause.into()))?;
        let layout = self.graph.layout_ref().provider_aftermath_causality();
        let semantic = publication.semantic_result();
        let outcome_field = layout
            .outcome_identity_locator
            .field_path()
            .fields()
            .first()
            .ok_or(InconsistentCanonicalRelationships)?;
        let mut selected = None;
        for created in semantic
            .created_entities()
            .iter()
            .filter(|created| created.key.kind == layout.entity_kind)
        {
            let row = publication
                .created_entity(execution, created.assigned)
                .map_err(|cause| {
                    if let worth_relational::facade::durability::RelationalAssociatedEffectRefusal::Recovery(
                        worth_relational::facade::durability::RelationalRecoveryStop::Request(cause)
                    ) = cause { aftermath_read_stop(cause) } else { InconsistentCanonicalRelationships }
                })?
                .ok_or(InconsistentCanonicalRelationships)?;
            let Some(AspectValue::UInt64(recorded_outcome)) = row.field(
                layout.outcome_identity_locator.aspect().aspect_key(),
                outcome_field,
            ) else {
                return Err(InconsistentCanonicalRelationships);
            };
            if *recorded_outcome != outcome.get() {
                continue;
            }
            if selected.replace((created.assigned, row)).is_some() {
                return Err(InconsistentCanonicalRelationships);
            }
        }
        let Some((_, row)) = selected else {
            return Ok(None);
        };
        decode_created(runtime, layout, semantic, &row, owner).map(Some)
    }
}

fn decode_created(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    layout: &WorthQueryAftermathCausalityLayout,
    semantic: &worth_relational::facade::transactions::RelationalCommitSemanticResult,
    row: &worth_relational::facade::durability::ReadmittedRelationalCreatedEntity<'_>,
    owner: worth_foundational::facade::WorldOwnerCoordinate,
) -> Result<WorthQueryCanonicalCorrectionFact, WorthQueryAftermathCausalityReadDenial> {
    use crate::domain_computation::primary_graph::provider::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial::InconsistentCanonicalRelationships;
    let fields = required_fields(layout)?;
    let aspect = layout.key_locator.aspect().aspect_key();
    let values = fields
        .iter()
        .map(|field| row.field(aspect, field).cloned())
        .collect();
    let fact = canonical_record::decode(
        runtime,
        row.entity_id(),
        (semantic.receipt().version_id, values),
        owner,
    )?;
    if &fact.child != semantic.receipt() {
        return Err(InconsistentCanonicalRelationships);
    }
    Ok(fact)
}
impl WorthQueryPrimaryGraphProvider {
    pub fn readmitted_original_causality(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        effect: &worth_relational::facade::durability::ReadmittedRelationalAssociatedEffect,
        owner: worth_foundational::facade::WorldOwnerCoordinate,
    ) -> Result<Option<WorthQueryCanonicalCorrectionFact>, WorthQueryAftermathCausalityReadDenial>
    {
        use crate::domain_computation::primary_graph::provider::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial::InconsistentCanonicalRelationships as Denied;
        let layout = self.graph.layout_ref().provider_aftermath_causality();
        let semantic = effect.semantic_result();
        let mut matching = semantic
            .created_entities()
            .iter()
            .filter(|created| created.key.kind == layout.entity_kind);
        let Some(created) = matching.next() else {
            return Ok(None);
        };
        if matching.next().is_some() {
            return Err(Denied);
        }
        let row = effect
            .created_entity(execution, created.assigned)
            .map_err(|_| Denied)?
            .ok_or(Denied)?;
        decode_created(runtime, layout, semantic, &row, owner).map(Some)
    }
}
