use super::field_authoring_patch::{AspectMutationMode, FieldAuthoringPatch};
use crate::internal_port::symbols::data::client_key::ClientKeyOwnerPort as _;

use serde::{Deserialize, Serialize};

use crate::identity::data::{EntityId, KindId, PartitionId, RelationId};
use crate::symbols::data::ClientKey;
use worth_foundational::facade::PortableRecordAspectPatch;

use crate::transactions::data::aspect_field_patch::AspectFieldPatch;

use crate::transactions::data::intents::materialization_intent::MaterializationMutationIntent;
use crate::transactions::data::primitives::{EntityReference, EntitySpec, RelationSpec};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkEntityCreateIntent {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub client_keys: Vec<ClientKey>,
    pub field_patches: Vec<AspectFieldPatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityAspectCreateIntent {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub client_key: ClientKey,
    pub aspect_patch: PortableRecordAspectPatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyEntityAspectPatchIntent {
    pub entity_id: EntityId,
    pub aspect_patch: PortableRecordAspectPatch,
    pub mode: AspectMutationMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateEntityFieldsIntent {
    pub entity_id: EntityId,
    pub fields: FieldAuthoringPatch,
}

impl UpdateEntityFieldsIntent {
    pub fn new(entity_id: EntityId, fields: AspectFieldPatch) -> Self {
        Self {
            entity_id,
            fields: fields.into(),
        }
    }
}

impl ApplyEntityAspectPatchIntent {
    pub fn new(entity_id: EntityId, aspect_patch: PortableRecordAspectPatch) -> Self {
        Self {
            entity_id,
            aspect_patch,
            mode: AspectMutationMode::RequirePresent,
        }
    }
}

/// A demand that one unchanged record be judged again under the rules this
/// candidate proposes.
///
/// Rules run only over what a candidate touches, and a candidate that changes
/// the meaning rules are read under changes nothing about the records that
/// meaning now governs. Without a way to say so, such a candidate would publish
/// with the new meaning and the existing records never judged by it. This
/// intent says exactly that and nothing more: the record is not rewritten, its
/// stored state and version are left alone, and it carries no change and no
/// event downstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevalidateEntityIntent {
    pub entity_id: crate::identity::data::EntityId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaceEntityIntent {
    pub entity_id: crate::identity::data::EntityId,
    pub replacement: EntitySpec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteEntityIntent {
    pub entity_id: crate::identity::data::EntityId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkRelationCreateIntent {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub client_keys: Vec<ClientKey>,
    pub endpoints: Vec<(EntityReference, EntityReference)>,
    pub field_patches: Vec<AspectFieldPatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationAspectCreateIntent {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub client_key: ClientKey,
    pub source: EntityReference,
    pub target: EntityReference,
    pub aspect_patch: PortableRecordAspectPatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyRelationAspectPatchIntent {
    pub relation_id: RelationId,
    pub aspect_patch: PortableRecordAspectPatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteRelationIntent {
    pub relation_id: RelationId,
}

/// Judge one live, unchanged relation under the candidate's rules. This is a
/// read demand: endpoints, payload, record versions and lineage do not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevalidateRelationIntent {
    pub relation_id: RelationId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRelationEndpointsIntent {
    pub relation_id: RelationId,
    pub kind_id: KindId,
    pub source: EntityReference,
    pub target: EntityReference,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CreateIntent {
    Entity(EntitySpec),
    EntityAspects(EntityAspectCreateIntent),
    BulkEntities(BulkEntityCreateIntent),
    Relation(RelationSpec),
    RelationAspects(RelationAspectCreateIntent),
    BulkRelations(BulkRelationCreateIntent),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntityMutationIntent {
    UpdateFields(UpdateEntityFieldsIntent),
    ApplyAspectPatch(ApplyEntityAspectPatchIntent),
    Replace(ReplaceEntityIntent),
    Delete(DeleteEntityIntent),
    Revalidate(RevalidateEntityIntent),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelationMutationIntent {
    UpdateEndpoints(UpdateRelationEndpointsIntent),
    ApplyAspectPatch(ApplyRelationAspectPatchIntent),
    Delete(DeleteRelationIntent),
    Revalidate(RevalidateRelationIntent),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MutationIntent {
    Create(CreateIntent),
    Entity(EntityMutationIntent),
    Relation(RelationMutationIntent),
    Materialization(MaterializationMutationIntent),
}

impl MutationIntent {
    /// Conservative retained size, including the inline intent and shared
    /// immutable backing reachable from it. Saturates on size overflow.
    pub fn estimated_retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>().saturating_add(self.retained_backing_bytes())
    }

    pub(crate) fn retained_backing_bytes(&self) -> usize {
        usize::try_from(self.owned_allocation_capacity_bytes()).unwrap_or(usize::MAX)
    }
}

impl MaterializationMutationIntent {
    fn owned_allocation_capacity_bytes(&self) -> u64 {
        match self {
            Self::SuspendEntity(_) | Self::SuspendRelation(_) => 0,
            Self::RematerializeEntity(intent) => intent.fields.owned_allocation_capacity_bytes(),
            Self::RematerializeRelation(intent) => intent.fields.owned_allocation_capacity_bytes(),
        }
    }
}

impl CreateIntent {
    fn owned_allocation_capacity_bytes(&self) -> u64 {
        match self {
            Self::Entity(spec) => entity_spec_bytes(spec),
            Self::EntityAspects(intent) => intent
                .client_key
                .owned_allocation_capacity_bytes()
                .saturating_add(intent.aspect_patch.owned_allocation_capacity_bytes() as u64),
            Self::BulkEntities(intent) => {
                client_key_vector_bytes(&intent.client_keys, intent.client_keys.capacity())
                    .saturating_add(field_patch_vector_bytes(
                        &intent.field_patches,
                        intent.field_patches.capacity(),
                    ))
            }
            Self::Relation(spec) => relation_spec_bytes(spec),
            Self::RelationAspects(intent) => intent
                .client_key
                .owned_allocation_capacity_bytes()
                .saturating_add(entity_reference_bytes(&intent.source))
                .saturating_add(entity_reference_bytes(&intent.target))
                .saturating_add(intent.aspect_patch.owned_allocation_capacity_bytes() as u64),
            Self::BulkRelations(intent) => {
                client_key_vector_bytes(&intent.client_keys, intent.client_keys.capacity())
                    .saturating_add(
                        (intent.endpoints.capacity()
                            * std::mem::size_of::<(EntityReference, EntityReference)>())
                            as u64,
                    )
                    .saturating_add(intent.endpoints.iter().fold(
                        0_u64,
                        |bytes, (source, target)| {
                            bytes
                                .saturating_add(entity_reference_bytes(source))
                                .saturating_add(entity_reference_bytes(target))
                        },
                    ))
                    .saturating_add(field_patch_vector_bytes(
                        &intent.field_patches,
                        intent.field_patches.capacity(),
                    ))
            }
        }
    }
}

impl EntityMutationIntent {
    fn owned_allocation_capacity_bytes(&self) -> u64 {
        match self {
            Self::UpdateFields(intent) => intent.fields.owned_allocation_capacity_bytes(),
            Self::ApplyAspectPatch(intent) => {
                intent.aspect_patch.owned_allocation_capacity_bytes() as u64
            }
            Self::Replace(intent) => entity_spec_bytes(&intent.replacement),
            Self::Delete(_) | Self::Revalidate(_) => 0,
        }
    }
}

impl RelationMutationIntent {
    fn owned_allocation_capacity_bytes(&self) -> u64 {
        match self {
            Self::UpdateEndpoints(intent) => entity_reference_bytes(&intent.source)
                .saturating_add(entity_reference_bytes(&intent.target)),
            Self::ApplyAspectPatch(intent) => {
                intent.aspect_patch.owned_allocation_capacity_bytes() as u64
            }
            Self::Delete(_) | Self::Revalidate(_) => 0,
        }
    }
}

fn entity_spec_bytes(spec: &EntitySpec) -> u64 {
    spec.client_key
        .owned_allocation_capacity_bytes()
        .saturating_add(spec.fields.owned_allocation_capacity_bytes())
}

fn relation_spec_bytes(spec: &RelationSpec) -> u64 {
    spec.client_key
        .owned_allocation_capacity_bytes()
        .saturating_add(entity_reference_bytes(&spec.source))
        .saturating_add(entity_reference_bytes(&spec.target))
        .saturating_add(spec.fields.owned_allocation_capacity_bytes())
}

fn entity_reference_bytes(reference: &EntityReference) -> u64 {
    match reference {
        EntityReference::Existing(_) => 0,
        EntityReference::Created(created) => created.client_key.owned_allocation_capacity_bytes(),
    }
}

fn client_key_vector_bytes(values: &[ClientKey], capacity: usize) -> u64 {
    values.iter().fold(
        (capacity * std::mem::size_of::<ClientKey>()) as u64,
        |bytes, key| bytes.saturating_add(key.owned_allocation_capacity_bytes()),
    )
}

fn field_patch_vector_bytes(values: &[AspectFieldPatch], capacity: usize) -> u64 {
    values.iter().fold(
        (capacity * std::mem::size_of::<AspectFieldPatch>()) as u64,
        |bytes, patch| bytes.saturating_add(patch.owned_allocation_capacity_bytes()),
    )
}

/// Operations used by the Relational owners.
pub trait MutationIntentOwnerPort: Sized {
    fn owned_allocation_capacity_bytes(&self) -> u64;
    /// The entity a delete intent removes.
    fn deleted_entity(&self) -> Option<EntityId>;
    /// The relation a delete intent removes.
    fn deleted_relation(&self) -> Option<RelationId>;
}

impl MutationIntentOwnerPort for MutationIntent {
    fn deleted_entity(&self) -> Option<EntityId> {
        match self {
            Self::Entity(EntityMutationIntent::Delete(delete)) => Some(delete.entity_id),
            _ => None,
        }
    }

    fn deleted_relation(&self) -> Option<RelationId> {
        match self {
            Self::Relation(RelationMutationIntent::Delete(delete)) => Some(delete.relation_id),
            _ => None,
        }
    }

    fn owned_allocation_capacity_bytes(&self) -> u64 {
        match self {
            Self::Create(intent) => intent.owned_allocation_capacity_bytes(),
            Self::Entity(intent) => intent.owned_allocation_capacity_bytes(),
            Self::Relation(intent) => intent.owned_allocation_capacity_bytes(),
            Self::Materialization(intent) => intent.owned_allocation_capacity_bytes(),
        }
    }
}
