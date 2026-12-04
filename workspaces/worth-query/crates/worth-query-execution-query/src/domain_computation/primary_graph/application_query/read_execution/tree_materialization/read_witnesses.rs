//! Revisions issued by the selected pin while it projects or filters a row.
use crate::domain_computation::primary_graph::application_attempt::fact::relation_field::RelationFieldRevision;
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectKey, FieldKey};
use worth_relational::facade::identity::RelationId;
use worth_relational::facade::{
    identity::{EntityId, KindId, VersionId},
    runtime::RelationalFieldRevision,
    runtime::{
        AdjacencyStructuralRevisionDenial, QueryPlanWitness, RelationalAdjacencyDirection,
        VisibilityProjectionView,
    },
};

use super::{
    projection_denial, ResultTreeWork, WorthQueryApplicationReadExecutionDenial as Denial,
};

type FieldAddress = (EntityId, AspectKey, FieldKey);
type AdjacencyAddress = (EntityId, KindId, RelationalAdjacencyDirection);

#[derive(Default)]
pub(super) struct ProjectionWitnesses {
    first_field: Option<(FieldAddress, Option<RelationalFieldRevision>)>,
    fields: BTreeMap<FieldAddress, Option<RelationalFieldRevision>>,
    relation_fields: BTreeMap<(RelationId, AspectKey, FieldKey), RelationFieldRevision>,
    adjacencies: BTreeMap<AdjacencyAddress, Option<VersionId>>,
}

impl ProjectionWitnesses {
    pub fn relation_field(
        &self,
        relation: RelationId,
        aspect: &AspectKey,
        field: &FieldKey,
    ) -> Option<&RelationFieldRevision> {
        self.relation_fields
            .get(&(relation, aspect.clone(), field.clone()))
    }
    pub fn field(
        &self,
        entity: EntityId,
        aspect: &AspectKey,
        field: &FieldKey,
    ) -> Option<Option<RelationalFieldRevision>> {
        if let Some(((record, name, key), revision)) = &self.first_field
            && (*record, name, key) == (entity, aspect, field)
        {
            return Some(*revision);
        }
        self.fields
            .get(&(entity, aspect.clone(), field.clone()))
            .copied()
    }
    pub fn adjacency(
        &self,
        entity: EntityId,
        kind: KindId,
        direction: RelationalAdjacencyDirection,
    ) -> Option<Option<VersionId>> {
        self.adjacencies.get(&(entity, kind, direction)).copied()
    }
}

pub(super) fn retain_relation_field(
    observed: RelationFieldRevision,
    work: &mut ResultTreeWork<'_, '_, '_>,
) -> Result<(), Denial> {
    let aspect = observed.locator.aspect().aspect_key();
    let [field] = observed.locator.field_path().fields() else {
        return Err(projection_denial(aspect.as_str()));
    };
    if work
        .witnesses
        .relation_field(observed.edge.relation_id, aspect, field)
        .is_none()
    {
        work.material_tree::<((RelationId, AspectKey, FieldKey), RelationFieldRevision)>(
            work.witnesses.relation_fields.len(),
        )?;
        work.material_text(aspect.as_str())?;
        work.material_text(field.as_str())?;
        work.witnesses.relation_fields.insert(
            (observed.edge.relation_id, aspect.clone(), field.clone()),
            observed,
        );
    }
    Ok(())
}

pub(super) fn retain_field(
    entity: EntityId,
    aspect: &AspectKey,
    field: &FieldKey,
    revision: Option<RelationalFieldRevision>,
    subject: &str,
    work: &mut ResultTreeWork<'_, '_, '_>,
) -> Result<(), Denial> {
    if work.witnesses.field(entity, aspect, field).is_some() {
        return Ok(());
    }
    work.charge_source_observation(1, subject)?;
    work.material_text(aspect.as_str())?;
    work.material_text(field.as_str())?;
    let address = (entity, aspect.clone(), field.clone());
    if work.witnesses.first_field.is_none() {
        work.witnesses.first_field = Some((address, revision));
    } else {
        work.material_tree::<(FieldAddress, Option<RelationalFieldRevision>)>(
            work.witnesses.fields.len(),
        )?;
        work.witnesses.fields.insert(address, revision);
    }
    Ok(())
}

pub(super) fn capture_adjacency(
    execution: &ExecutionRequest<'_, '_>,
    projection: &VisibilityProjectionView,
    entity: EntityId,
    kind: KindId,
    direction: RelationalAdjacencyDirection,
    subject: &str,
    work: &mut ResultTreeWork<'_, '_, '_>,
) -> Result<(), Denial> {
    if work.witnesses.adjacency(entity, kind, direction).is_some() {
        return Ok(());
    }
    let revision = projection
        .bounded_adjacency_structural_revision(execution, entity, kind, direction, 1)
        .map_err(|cause| match cause {
            AdjacencyStructuralRevisionDenial::Execution(cause) => {
                super::super::relational_read_denial(cause, subject)
            }
            AdjacencyStructuralRevisionDenial::WorkBudgetExceeded => {
                super::super::read_execution_denial(
                    super::super::WorthQueryApplicationReadExecutionDenialKind::WorkLimitExceeded,
                    subject,
                )
            }
            _ => projection_denial(subject),
        })?;
    work.charge_source_observation(revision.work_units(), subject)?;
    retain_adjacency((entity, kind, direction), revision.revision(), work)
}

fn retain_adjacency(
    address: AdjacencyAddress,
    revision: Option<VersionId>,
    work: &mut ResultTreeWork<'_, '_, '_>,
) -> Result<(), Denial> {
    if !work.witnesses.adjacencies.contains_key(&address) {
        work.material_tree::<(AdjacencyAddress, Option<VersionId>)>(
            work.witnesses.adjacencies.len(),
        )?;
        work.witnesses.adjacencies.insert(address, revision);
    }
    Ok(())
}

pub(super) fn capture_plan(
    witness: &QueryPlanWitness,
    subject: &str,
    work: &mut ResultTreeWork<'_, '_, '_>,
) -> Result<(), Denial> {
    for (entity, _, locator, revision) in witness.fields() {
        let [field] = locator.field_path().fields() else {
            return Err(projection_denial(subject));
        };
        retain_field(
            entity,
            locator.aspect().aspect_key(),
            field,
            revision,
            subject,
            work,
        )?;
    }
    for witness in witness.adjacencies() {
        retain_adjacency(
            (witness.anchor, witness.kind, witness.direction),
            witness.revision,
            work,
        )?;
    }
    Ok(())
}
