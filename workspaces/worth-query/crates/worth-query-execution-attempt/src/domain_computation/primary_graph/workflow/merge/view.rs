//! Workflow records as one exact commit holds them.
use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, AspectValue, AuthoritativeRecordAspectState,
    ContractValidatedAspectValueView, FieldKey,
};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::identity::{EntityId, KindId, PartitionId, RelationId};
use worth_relational::facade::runtime::{
    ProjectionAspectRequirement, ProjectionAspectScope, RelationalAdjacencyDirection as Direction,
    RelationalRuntime, VisibilityProjectionView,
};
use worth_relational::facade::storage::RecordLifecycleState;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;

use super::WorkflowMergeDenial as Denial;
use crate::domain_computation::primary_graph::application_attempt::observation::WorthQueryApplicationFieldObservation;

/// Every value of one record. An aspect of one value has no field.
pub type WorkflowFields = BTreeMap<(AspectKey, Option<FieldKey>), AspectValue>;

/// Everything one aspect holds: its one value, or each of its fields'.
pub(super) type WorkflowAspect = Vec<(Option<FieldKey>, Vec<u8>)>;

/// A relation at one end, and the record at its other.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct WorkflowEdge {
    pub other: EntityId,
    pub relation: RelationId,
}

pub struct WorkflowView<'a> {
    view: VisibilityProjectionView,
    execution: &'a ExecutionRequest<'a, 'a>,
}

impl<'a> WorkflowView<'a> {
    pub fn open(
        runtime: &RelationalRuntime,
        execution: &'a ExecutionRequest<'a, 'a>,
        basis: &AdmittedRelationalBranchBasis,
    ) -> Result<Self, Denial> {
        let view = runtime
            .read_truth()
            .project_observation(&basis.observation())
            .map_err(|_| Denial::HistoryUnavailable)?;
        Ok(Self { view, execution })
    }

    pub(super) const fn projection(
        &self,
    ) -> (&VisibilityProjectionView, &'a ExecutionRequest<'a, 'a>) {
        (&self.view, self.execution)
    }

    /// The record's kind and fields, where it is live.
    pub fn entity(&self, id: EntityId) -> Result<Option<(KindId, WorkflowFields)>, Denial> {
        self.view
            .read_exact_entity_state(self.execution, id, |metadata, state| {
                (metadata.entity_id == id).then(|| (metadata.kind_id, fields(state)))
            })
            .map(Option::flatten)
            .map_err(|_| Denial::RecordUnreadable)
    }

    /// What the record holds of an aspect. Absent where it has none, whatever
    /// revision it once had one at.
    pub(super) fn aspect(
        &self,
        id: EntityId,
        aspect: &AspectKey,
    ) -> Result<Option<WorkflowAspect>, Denial> {
        self.view
            .read_exact_entity_state(self.execution, id, |metadata, state| {
                let held = (metadata.entity_id == id).then_some(state).flatten()?;
                let mut entries = held.aspects().entries();
                let (_, value) = entries.find(|(of, _)| *of == aspect)?;
                let image = canonical_aspect_value_bytes;
                Some(match value.view() {
                    ContractValidatedAspectValueView::Scalar(value) => vec![(None, image(value))],
                    ContractValidatedAspectValueView::Struct(held) => {
                        let named = |(field, value): (&FieldKey, &AspectValue)| {
                            (Some(field.clone()), image(value))
                        };
                        held.fields().map(named).collect()
                    }
                })
            })
            .map(Option::flatten)
            .map_err(|_| Denial::RecordUnreadable)
    }

    pub fn holds(&self, id: EntityId) -> Result<bool, Denial> {
        Ok(self.entity(id)?.is_some())
    }

    /// A field's value, with its text resolved.
    pub fn field(
        &self,
        id: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<Option<AspectValue>, Denial> {
        let [field] = locator.field_path().fields() else {
            return Err(Denial::RecordUnreadable);
        };
        let aspect = locator.aspect().aspect_key();
        let scope =
            ProjectionAspectScope::from_requirements([ProjectionAspectRequirement::fields(
                aspect.clone(),
                [field.clone()],
            )]);
        let read = self
            .view
            .entity_record_with_projection_scope(self.execution, id, scope, |record| {
                (record.lifecycle() == RecordLifecycleState::Live).then(|| {
                    let observed = record.observe_aspect_field(aspect, field)?;
                    WorthQueryApplicationFieldObservation::from(observed).into_value()
                })
            })
            .map_err(|_| Denial::RecordUnreadable)?;
        Ok(read.flatten())
    }

    pub fn text(
        &self,
        id: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<Option<String>, Denial> {
        match self.field(id, locator)? {
            None => Ok(None),
            Some(value) => match value.raw_text() {
                Some(text) => Ok(Some(text.to_owned())),
                None => Err(Denial::RecordUnreadable),
            },
        }
    }

    pub fn u64(&self, id: EntityId, locator: &AspectFieldLocator) -> Result<Option<u64>, Denial> {
        match self.field(id, locator)? {
            None => Ok(None),
            Some(AspectValue::UInt64(value)) => Ok(Some(value)),
            Some(_) => Err(Denial::RecordUnreadable),
        }
    }

    /// The record three coordinate fields name, where they are set.
    pub fn named(
        &self,
        id: EntityId,
        [partition, slot, generation]: [&AspectFieldLocator; 3],
    ) -> Result<Option<EntityId>, Denial> {
        let coordinates = (
            self.u64(id, partition)?,
            self.u64(id, slot)?,
            self.u64(id, generation)?,
        );
        let (Some(partition), Some(slot), Some(generation)) = coordinates else {
            return Ok(None);
        };
        let narrow = |value| u32::try_from(value).map_err(|_| Denial::RecordUnreadable);
        Ok(Some(EntityId::new(
            PartitionId::new(narrow(partition)?),
            slot,
            narrow(generation)?,
        )))
    }

    /// Every relation of one kind at `anchor`, in record order.
    ///
    /// Complexity: O(relations of the kind at the anchor).
    pub fn edges(
        &self,
        anchor: EntityId,
        kind: KindId,
        direction: Direction,
    ) -> Result<Vec<WorkflowEdge>, Denial> {
        let read = match direction {
            Direction::Outgoing => {
                self.view
                    .bounded_outgoing_relations_of_kind(self.execution, anchor, kind, None)
            }
            Direction::Incoming => {
                self.view
                    .bounded_incoming_relations_of_kind(self.execution, anchor, kind, None)
            }
        };
        let read = read
            .map_err(|_| Denial::RecordUnreadable)?
            .map_err(|_| Denial::RecordUnreadable)?;
        let mut edges: Vec<_> = read
            .into_records()
            .into_iter()
            .map(|record| WorkflowEdge {
                other: match direction {
                    Direction::Outgoing => record.target,
                    Direction::Incoming => record.source,
                },
                relation: record.relation_id,
            })
            .collect();
        edges.sort_unstable();
        Ok(edges)
    }

    /// The one record a relation of this kind leads to.
    pub fn only(&self, anchor: EntityId, kind: KindId) -> Result<Option<EntityId>, Denial> {
        match self.edges(anchor, kind, Direction::Outgoing)?.as_slice() {
            [] => Ok(None),
            [edge] => Ok(Some(edge.other)),
            _ => Err(Denial::RecordUnreadable),
        }
    }
}

fn fields(state: Option<&AuthoritativeRecordAspectState>) -> WorkflowFields {
    let mut fields = WorkflowFields::new();
    for (aspect, value) in state
        .into_iter()
        .flat_map(|state| state.aspects().entries())
    {
        match value.view() {
            ContractValidatedAspectValueView::Scalar(value) => {
                fields.insert((aspect.clone(), None), value.clone());
            }
            ContractValidatedAspectValueView::Struct(held) => {
                let named = |(field, value): (&FieldKey, &AspectValue)| {
                    ((aspect.clone(), Some(field.clone())), value.clone())
                };
                fields.extend(held.fields().map(named));
            }
        }
    }
    fields
}
