use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_foundational::facade::{AspectFieldLocator, AspectValue, PortableAspectContractBasis};
use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_relational::facade::transactions::EntityReference;

pub mod emission;
pub use emission::{WorthQueryAdmittedApplicationEmissionBatch, WorthQueryApplicationEmission};

/// An entity handle usable only inside the effect program that produced it: an
/// existing entity from the read set, or one the program creates.
///
/// Get one from the builder's `existing_entity`, `projected_entity`, or
/// `create_entity`, then write fields or link relations through it. A handle
/// from another effect program is refused.
pub struct WorthQueryApplicationEffectEntity<Schema, Entity> {
    pub(crate) reference: EntityReference,
    pub(crate) entity: String,
    pub(crate) created_effect: Option<usize>,
    pub(crate) program: Arc<()>,
    pub(crate) _marker: PhantomData<fn() -> (Schema, Entity)>,
}

impl<Schema, Entity> WorthQueryApplicationEffectEntity<Schema, Entity> {
    #[doc(hidden)]
    pub fn new_for_test(
        reference: EntityReference,
        entity: String,
        created_effect: Option<usize>,
        program: Arc<()>,
        _marker: PhantomData<fn() -> (Schema, Entity)>,
    ) -> Self {
        Self {
            reference,
            entity,
            created_effect,
            program,
            _marker,
        }
    }

    pub fn for_fragment(
        &self,
    ) -> crate::domain_computation::primary_graph::fragment_view::CandidateEntity<Entity> {
        crate::domain_computation::primary_graph::fragment_view::CandidateEntity {
            erased: crate::domain_computation::primary_graph::fragment_view::ErasedCandidate {
                reference: self.reference.clone(),
                entity: self.entity.clone(),
                created_effect: self.created_effect,
                program: Arc::clone(&self.program),
            },
            marker: PhantomData,
        }
    }
}

impl WorthQueryApplicationEffectEntity<(), ()> {
    #[inline(always)]
    pub(crate) fn into_typed<S, E>(self) -> WorthQueryApplicationEffectEntity<S, E> {
        WorthQueryApplicationEffectEntity {
            reference: self.reference,
            entity: self.entity,
            created_effect: self.created_effect,
            program: self.program,
            _marker: PhantomData,
        }
    }
}

impl crate::ports::EffectEntityErasedInternalPort for WorthQueryApplicationEffectEntity<(), ()> {
    fn into_typed<S, E>(self) -> WorthQueryApplicationEffectEntity<S, E> {
        Self::into_typed(self)
    }
}

/// Only the creating effect program can initialize this new relation's payload.
pub struct WorthQueryApplicationCreatedRelation<Schema, Relation, From, To> {
    pub(crate) relation:
        worth_query_installation::facade::ApplicationRelationRef<Schema, Relation, From, To>,
    pub(crate) created_effect: usize,
    pub(crate) program: Arc<()>,
}

impl<Schema, Entity> crate::ports::EffectEntityInternalPort<Schema, Entity>
    for WorthQueryApplicationEffectEntity<Schema, Entity>
{
    fn from_parts(
        reference: EntityReference,
        entity: String,
        created_effect: Option<usize>,
        program: Arc<()>,
    ) -> Self {
        Self {
            reference,
            entity,
            created_effect,
            program,
            _marker: PhantomData,
        }
    }

    fn reference(&self) -> &EntityReference {
        &self.reference
    }

    fn entity(&self) -> &str {
        &self.entity
    }

    fn created_effect(&self) -> Option<usize> {
        self.created_effect
    }

    fn program(&self) -> &Arc<()> {
        &self.program
    }
}

impl<Schema, Relation, From, To>
    crate::ports::CreatedRelationInternalPort<Schema, Relation, From, To>
    for WorthQueryApplicationCreatedRelation<Schema, Relation, From, To>
{
    fn from_parts(
        relation: worth_query_installation::facade::ApplicationRelationRef<
            Schema,
            Relation,
            From,
            To,
        >,
        created_effect: usize,
        program: Arc<()>,
    ) -> Self {
        Self {
            relation,
            created_effect,
            program,
        }
    }

    fn relation(
        &self,
    ) -> &worth_query_installation::facade::ApplicationRelationRef<Schema, Relation, From, To> {
        &self.relation
    }

    fn created_effect(&self) -> usize {
        self.created_effect
    }

    fn program(&self) -> &Arc<()> {
        &self.program
    }
}

#[derive(Clone)]
pub struct WorthQueryApplicationOptionalFieldWrite {
    pub contract: PortableAspectContractBasis,
    pub value: Option<AspectValue>,
}

#[derive(Clone)]
pub enum WorthQueryApplicationRealizedEffect {
    CreateEntity {
        kind: KindId,
        key: String,
        fields: BTreeMap<AspectFieldLocator, AspectValue>,
        secret_fields: Option<
            Box<
                BTreeMap<
                    AspectFieldLocator,
                    worth_relational::facade::transactions::PendingSecretField,
                >,
            >,
        >,
        partition: WorthQueryApplicationCreationPartition,
    },
    UpdateEntity {
        entity: String,
        entity_id: EntityId,
        fields: BTreeMap<AspectFieldLocator, AspectValue>,
    },
    PatchEntityFields {
        entity: String,
        entity_id: EntityId,
        mode: worth_relational::facade::transactions::AspectMutationMode,
        fields: BTreeMap<AspectFieldLocator, WorthQueryApplicationOptionalFieldWrite>,
    },
    DeleteEntity {
        entity_id: EntityId,
    },
    CreateRelation {
        kind: KindId,
        key: String,
        from: EntityReference,
        to: EntityReference,
        fields: BTreeMap<AspectFieldLocator, AspectValue>,
    },
    WriteRelationField(Box<WorthQueryApplicationRelationFieldWrite>),
    DeleteRelation {
        relation_id: RelationId,
    },
    Emit(WorthQueryApplicationEmission),
    RemoveAspect {
        entity: String,
        entity_id: EntityId,
        contract: PortableAspectContractBasis,
        fields: Vec<AspectFieldLocator>,
    },
}

#[derive(Clone)]
pub struct WorthQueryApplicationRelationFieldWrite {
    pub relation: String,
    pub observed: super::super::fact::relation_field::RelationFieldRevision,
    pub contract: PortableAspectContractBasis,
    pub value: AspectValue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationCreationPartition {
    Issued,
    Context(worth_relational::facade::identity::PartitionId),
}

impl WorthQueryApplicationCreationPartition {
    pub fn resolve(
        self,
        issued: worth_relational::facade::identity::PartitionId,
    ) -> worth_relational::facade::identity::PartitionId {
        match self {
            Self::Issued => issued,
            Self::Context(partition) => partition,
        }
    }
}
