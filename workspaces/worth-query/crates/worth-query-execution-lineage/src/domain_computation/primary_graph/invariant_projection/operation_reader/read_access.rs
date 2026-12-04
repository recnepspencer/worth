use super::*;
use worth_query_declaration::facade::application_schema::ApplicationEntityRef;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;

#[path = "read_access/lineage.rs"]
pub mod lineage;
#[path = "read_access/orbit.rs"]
pub mod orbit;
#[path = "read_access/walk.rs"]
pub mod walk;

impl<'reader, 'runtime, Schema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<
        'reader,
        'runtime,
        Schema,
        Operation,
        MUTABLE,
    >
where
    Schema: ApplicationSchema,
{
    /// Validate a read-issued input at this exact candidate without minting a target.
    pub fn captured_input_source<Entity>(
        &self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<
        worth_relational::facade::identity::EntityId,
        WorthQueryInvariantProjectionTraversalDenial,
    >
    where
        Entity: ApplicationEntityMarkerIdentity<Schema> + OperationReads<Operation>,
    {
        let phase = self
            .reader
            .native
            .candidate_identity()
            .map(|id| id.qualification());
        let native = identity.native_identity();
        if phase.is_none()
            || native.phase != phase
            || !native.local_to(self.reader.authority_identity, phase, Entity::IDENTIFIER)
        {
            return Err(
                WorthQueryInvariantProjectionTraversalDenial::foreign_identity(Entity::IDENTIFIER),
            );
        }
        Ok(native.entity_id)
    }

    /// Every commit moves the version, so an answer that uses it is untracked.
    pub fn version(&self) -> worth_relational::facade::identity::VersionId {
        self.reader.version()
    }

    /// The actual Native runtime that owns this projection. This is descriptive
    /// identity for comparing stored references, not admission or mutation authority.
    pub fn runtime_instance_id(&self) -> u64 {
        self.reader.native.runtime_instance_id()
    }

    /// Reacquire a descriptive historical endpoint at this operation's actual
    /// image. Live kind, phase, entity-read admission and authorization all apply.
    pub fn resolve_historical_entity<Entity>(
        &mut self,
        _entity: ApplicationEntityRef<Schema, Entity>,
        id: worth_foundational::facade::EntityId,
    ) -> Result<WorthQueryInvariantEntityIdentity<Schema, Entity>, WorthQueryCurrentOutputDenial>
    where
        Entity: ApplicationEntityMarkerIdentity<Schema> + OperationReads<Operation>,
    {
        let execution = *self.reader.execution;
        self.live_current_identity(
            &execution,
            Entity::IDENTIFIER,
            worth_relational::facade::identity::EntityId::new(
                worth_relational::facade::identity::PartitionId::new(id.partition_id.0),
                id.local_slot.0,
                id.generation.0,
            ),
        )
    }

    pub fn resolve_entity<Aspect, Entity, Field, Value>(
        &mut self,

        field: Field,
        value: Value,
    ) -> Result<WorthQueryInvariantEntityIdentity<Schema, Entity>, WorthQueryEntityResolutionDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
    {
        let _execution = self.reader.execution;
        self.reader.resolve_entity(field, value)
    }

    pub fn resolve_optional_entity<Aspect, Entity, Field, Value>(
        &mut self,

        field: Field,
        value: Value,
    ) -> Result<
        Option<WorthQueryInvariantEntityIdentity<Schema, Entity>>,
        WorthQueryEntityResolutionDenial,
    >
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
    {
        let _execution = self.reader.execution;
        self.reader.resolve_optional_entity(field, value)
    }

    #[inline(always)]
    pub fn field<Entity, Aspect, Field, Value>(
        &mut self,

        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        field: Field,
    ) -> Option<Value>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationReadableScalarValueBinding,
    {
        let _execution = self.reader.execution;
        self.reader.field(identity, field)
    }
}

impl<Schema: ApplicationSchema, Operation>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation>
{
    pub fn restrict_opaque_projection_to_reads(&mut self) {
        self.opaque_read_only = true;
    }

    /// Issues an admitted operation target. Opaque decision reads carry no target authority.
    #[inline(always)]
    pub fn mutation_target<Entity>(
        &self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<Schema, Entity>,
        WorthQueryInvariantProjectionTraversalDenial,
    > {
        Ok(super::mutation_target::projection_target(
            identity.native_identity(),
            &self.reader.native,
            self.reader.authority_identity,
            self.runtime_authority,
            self.binding_identity,
            self.admission_identity,
            self.opaque_read_only,
        )?
        .into_typed())
    }

    #[inline(always)]
    pub fn operation_mutation_target<Entity>(
        &self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<Schema, Entity>,
        WorthQueryInvariantProjectionTraversalDenial,
    > {
        Ok(super::mutation_target::projection_target(
            identity.native_identity(),
            &self.reader.native,
            self.reader.authority_identity,
            self.runtime_authority,
            self.binding_identity,
            self.admission_identity,
            false,
        )?
        .into_typed())
    }
}

impl<Schema: ApplicationSchema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation, MUTABLE>
{
    #[inline(always)]
    pub fn relations_from<Relation, From, To>(
        &mut self,

        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        from: &WorthQueryInvariantEntityIdentity<Schema, From>,
    ) -> Result<
        Vec<WorthQueryInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantProjectionTraversalDenial,
    >
    where
        Relation: OperationReads<Operation>,
    {
        let _execution = self.reader.execution;
        self.reader.relations_from(relation, from)
    }

    #[inline(always)]
    pub fn relations_to<Relation, From, To>(
        &mut self,

        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        to: &WorthQueryInvariantEntityIdentity<Schema, To>,
    ) -> Result<
        Vec<WorthQueryInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantProjectionTraversalDenial,
    >
    where
        Relation: OperationReads<Operation>,
    {
        let _execution = self.reader.execution;
        self.reader.relations_to(relation, to)
    }

    pub fn summarize_exclusive_incoming<Relation, From, To, Aspect, Field, Value>(
        &mut self,

        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        field: Field,
        target: &WorthQueryInvariantEntityIdentity<Schema, To>,
    ) -> Result<super::super::WorthQueryInvariantAggregate<Value>, WorthQueryInvariantAggregateDenial>
    where
        Relation: OperationReads<Operation>,
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = From,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationSignedAggregateValueBinding,
    {
        let _execution = self.reader.execution;
        self.reader
            .summarize_exclusive_incoming(relation, field, target)
    }
}
