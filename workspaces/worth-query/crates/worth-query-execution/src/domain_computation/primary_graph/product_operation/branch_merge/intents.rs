//! The Native mutations that turn the target's records into the merged ones.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::{AspectValue, PortableRecordAspectPatch};
use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_relational::facade::lineage::{LineageRecordTarget, PendingBirthTarget};
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    planned_single_field_locator, ApplyRelationAspectPatchIntent, AspectFieldPatch,
    AspectMutationMode, CreateIntent, CreatedEntityRef, CreatedRelationRef, DeleteEntityIntent,
    DeleteRelationIntent, EntityMutationIntent, EntityReference, EntitySpec, FieldAuthoringPatch,
    MutationIntent, RecordRef, RelationMutationIntent, RelationSpec, UpdateEntityFieldsIntent,
    UpdateRelationEndpointsIntent, WorkerIntentBatch,
};

use super::policies::FieldRef;
use super::records::{EntityState, Fields, RelationState};

/// Every mutation of one merge, in the order their records need each other.
#[derive(Default)]
pub(super) struct MergeIntents {
    created: BTreeMap<EntityId, EntityReference>,
    named_relations: BTreeMap<RelationId, CreatedRelationRef>,
    removed: BTreeSet<LineageRecordTarget>,
    births: Vec<(EntityId, EntitySpec)>,
    /// Creations of records no branch of this Home holds, with no identity yet.
    imported: Vec<MutationIntent>,
    updates: Vec<UpdateEntityFieldsIntent>,
    edges: Vec<MutationIntent>,
    cuts: Vec<MutationIntent>,
    deletions: Vec<MutationIntent>,
}

/// Under which identity a record is created here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Birth {
    /// The one it already has on another branch.
    Carried,
    /// One of its own, because this branch once held the record's and retired
    /// it. What names the record in the same change names the new one.
    Fresh,
}

impl Birth {
    pub(super) fn entity_reference(self, source: EntityId, kind_id: KindId) -> CreatedEntityRef {
        CreatedEntityRef {
            partition_id: source.partition_id,
            kind_id,
            client_key: self.client_key(&RecordRef::Entity(source)),
        }
    }

    fn client_key(self, record: &RecordRef) -> ClientKey {
        match self {
            Self::Carried => ClientKey::carried(record),
            Self::Fresh => {
                let (class, partition, slot, generation) = match record {
                    RecordRef::Entity(id) => ('e', id.partition_id, id.local_slot, id.generation),
                    RecordRef::Relation(id) => ('r', id.partition_id, id.local_slot, id.generation),
                };
                ClientKey::raw(format!(
                    "restored:{class}:{}:{}:{}",
                    partition.0, slot.0, generation.0
                ))
            }
        }
    }
}

impl MergeIntents {
    /// Create the source's record here.
    pub(super) fn create_entity(&mut self, state: &EntityState, birth: Birth) {
        let reference = birth.entity_reference(state.id, state.kind);
        let client_key = reference.client_key.clone();
        self.created.insert(state.id, EntityReference::Created(reference));
        self.births.push((
            state.id,
            EntitySpec {
                partition_id: state.id.partition_id,
                kind_id: state.kind,
                client_key,
                fields: patch(&state.fields),
            },
        ));
    }

    /// A creation of a record no branch of this Home holds.
    pub(super) fn create_imported(&mut self, creation: CreateIntent) {
        let births = match creation {
            CreateIntent::Relation(_) => &mut self.edges,
            _ => &mut self.imported,
        };
        births.push(MutationIntent::Create(creation));
    }

    /// Retarget a relation of the target to records it names itself.
    pub(super) fn retarget_imported(&mut self, moved: UpdateRelationEndpointsIntent) {
        self.edges.push(MutationIntent::Relation(
            RelationMutationIntent::UpdateEndpoints(moved),
        ));
    }

    pub(super) fn pending_name(&self, record: LineageRecordTarget) -> Option<PendingBirthTarget> {
        match record {
            LineageRecordTarget::Entity(id) => match self.created.get(&id)? {
                EntityReference::Created(reference) => {
                    Some(PendingBirthTarget::CreatedEntity(reference.clone()))
                }
                _ => None,
            },
            LineageRecordTarget::Relation(id) => self
                .named_relations
                .get(&id)
                .cloned()
                .map(PendingBirthTarget::CreatedRelation),
        }
    }

    pub(super) fn retires(&self, record: LineageRecordTarget) -> bool {
        self.removed.contains(&record)
    }

    pub(super) fn creates(&self, id: EntityId) -> bool {
        self.created.contains_key(&id)
    }

    pub(super) fn entity_updates(&self) -> impl Iterator<Item = &UpdateEntityFieldsIntent> {
        self.updates.iter()
    }

    pub(super) fn entity_births(&self) -> impl Iterator<Item = (EntityId, &AspectFieldPatch)> {
        self.births.iter().map(|(id, spec)| (*id, &spec.fields))
    }

    /// Set or clear fields of a record the target holds as `held`.
    pub(super) fn update_entity(
        &mut self,
        held: &EntityState,
        changes: &BTreeMap<FieldRef, Option<AspectValue>>,
    ) {
        if changes.is_empty() {
            return;
        }
        let aspects = |fields: &mut dyn Iterator<Item = &FieldRef>| {
            fields
                .map(|field| field.aspect.clone())
                .collect::<BTreeSet<_>>()
        };
        let held_aspects = aspects(&mut held.fields.keys());
        let after = held
            .fields
            .keys()
            .filter(|field| !matches!(changes.get(*field), Some(None)))
            .chain(
                changes
                    .iter()
                    .filter(|(_, value)| value.is_some())
                    .map(|(field, _)| field),
            );
        let after_aspects = aspects(&mut after.into_iter());
        let locator = |field: &FieldRef| {
            planned_single_field_locator(field.aspect.clone(), field.field.clone())
        };
        let sets = changes
            .iter()
            .filter_map(|(field, value)| Some((locator(field), value.clone()?)))
            .collect();
        let clears: Vec<_> = changes
            .iter()
            .filter(|(field, value)| value.is_none() && after_aspects.contains(&field.aspect))
            .map(|(field, _)| locator(field))
            .collect();
        let aspect_clears: Vec<_> = held_aspects.difference(&after_aspects).cloned().collect();
        let births = after_aspects.difference(&held_aspects).next().is_some();
        let mode = if births || !aspect_clears.is_empty() {
            AspectMutationMode::UpsertOptionalOrNoopClear
        } else {
            AspectMutationMode::RequirePresent
        };
        self.updates.push(UpdateEntityFieldsIntent {
            entity_id: held.id,
            fields: FieldAuthoringPatch {
                field_sets: AspectFieldPatch::new(sets),
                field_clears: clears,
                aspect_clears,
                mode,
            },
        });
    }

    pub(super) fn delete_entity(&mut self, id: EntityId) {
        self.removed.insert(LineageRecordTarget::Entity(id));
        self.deletions
            .push(MutationIntent::Entity(EntityMutationIntent::Delete(
                DeleteEntityIntent { entity_id: id },
            )));
    }

    /// Create the source's relation here. Its endpoints are named as the target
    /// names them.
    pub(super) fn create_relation(&mut self, state: &RelationState, birth: Birth) {
        let client_key = birth.client_key(&RecordRef::Relation(state.id));
        self.named_relations.insert(
            state.id,
            CreatedRelationRef {
                partition_id: state.id.partition_id,
                kind_id: state.kind,
                client_key: client_key.clone(),
                source: self.endpoint(state.from),
                target: self.endpoint(state.to),
            },
        );
        let spec = RelationSpec {
            partition_id: state.id.partition_id,
            kind_id: state.kind,
            client_key,
            source: self.endpoint(state.from),
            target: self.endpoint(state.to),
            fields: patch(&state.fields),
        };
        self.edges
            .push(MutationIntent::Create(CreateIntent::Relation(spec)));
    }

    pub(super) fn retarget_relation(&mut self, state: &RelationState) {
        let intent = UpdateRelationEndpointsIntent {
            relation_id: state.id,
            kind_id: state.kind,
            source: self.endpoint(state.from),
            target: self.endpoint(state.to),
        };
        self.edges.push(MutationIntent::Relation(
            RelationMutationIntent::UpdateEndpoints(intent),
        ));
    }

    pub(super) fn update_relation_payload(
        &mut self,
        relation_id: RelationId,
        aspect_patch: PortableRecordAspectPatch,
    ) {
        self.edges.push(MutationIntent::Relation(
            RelationMutationIntent::ApplyAspectPatch(ApplyRelationAspectPatchIntent {
                relation_id,
                aspect_patch,
            }),
        ));
    }

    pub(super) fn delete_relation(&mut self, state: &RelationState) {
        self.removed.insert(LineageRecordTarget::Relation(state.id));
        self.cuts
            .push(MutationIntent::Relation(RelationMutationIntent::Delete(
                DeleteRelationIntent {
                    relation_id: state.id,
                },
            )));
    }

    fn endpoint(&self, id: EntityId) -> EntityReference {
        self.created
            .get(&id)
            .cloned()
            .unwrap_or(EntityReference::Existing(id))
    }

    /// `None` where the target already holds the merged records.
    pub(super) fn into_batch(self) -> Option<WorkerIntentBatch> {
        let births = self
            .births
            .into_iter()
            .map(|(_, spec)| MutationIntent::Create(CreateIntent::Entity(spec)));
        let updates = self
            .updates
            .into_iter()
            .map(|update| MutationIntent::Entity(EntityMutationIntent::UpdateFields(update)));
        let mut intents = births
            .chain(self.imported)
            .chain(updates)
            .chain(self.cuts)
            .chain(self.edges)
            .chain(self.deletions)
            .peekable();
        if intents.peek().is_none() {
            return None;
        }
        let batch = WorkerIntentBatch::new("branch-merge");
        Some(intents.fold(batch, WorkerIntentBatch::push))
    }
}

pub(super) fn patch(fields: &Fields) -> AspectFieldPatch {
    AspectFieldPatch::new(
        fields
            .iter()
            .map(|(field, value)| {
                let locator =
                    planned_single_field_locator(field.aspect.clone(), field.field.clone());
                (locator, value.clone())
            })
            .collect(),
    )
}
