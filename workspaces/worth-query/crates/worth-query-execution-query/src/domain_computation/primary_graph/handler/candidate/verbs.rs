use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
use worth_query_declaration::facade::application_schema::{
    ApplicationEffectMarkerIdentity, ApplicationEffectRef, ApplicationExternalEffectBinding,
    ApplicationStructuredValueBinding, OperationEmits,
};
use worth_query_installation::facade::{
    ApplicationEntityRef, ApplicationRelationRef, OperationCreates, OperationDeletes,
    OperationLinks,
};

use super::CandidateWriter;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationEffectEntity, WorthQueryApplicationEntityKey,
};
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

impl<Schema, Binding> CandidateWriter<'_, Schema, Binding>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    #[inline(always)]
    pub fn create_entity<Entity>(
        &mut self,
        entity: ApplicationEntityRef<Schema, Entity>,
        key: WorthQueryApplicationEntityKey<Schema, Entity>,
    ) -> Result<WorthQueryApplicationEffectEntity<Schema, Entity>, WorthQueryApplicationAttemptDenial>
    where
        Entity: OperationCreates<Binding::Operation>,
    {
        self.candidate.create_entity(entity, key)
    }

    #[inline(always)]
    pub fn create_entity_in_context<Entity, ContextEntity>(
        &mut self,
        context: &WorthQueryApplicationEffectEntity<Schema, ContextEntity>,
        entity: ApplicationEntityRef<Schema, Entity>,
        key: WorthQueryApplicationEntityKey<Schema, Entity>,
    ) -> Result<WorthQueryApplicationEffectEntity<Schema, Entity>, WorthQueryApplicationAttemptDenial>
    where
        Entity: OperationCreates<Binding::Operation>,
    {
        self.candidate
            .create_entity_in_context(context, entity, key)
    }

    #[inline(always)]
    pub fn initialize_field<Entity, Aspect, Field, Value>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Value,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Entity: OperationCreates<Binding::Operation>,
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
    {
        self.candidate.initialize_field(target, field, value)
    }

    /// Requires a write declaration for the selection's marker.
    ///
    /// ```compile_fail,E0277
    /// use worth_query_execution_query::facade::primary_graph::{CandidateWriter, WorthQueryApplicationEffectEntity};
    /// use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
    /// use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
    /// use worth_query_declaration::facade::application_schema::ApplicationSchema;
    /// fn write<S: ApplicationSchema, B: ApplicationMutationBinding<S>, F: RecordSelection>(
    ///     writer: &mut CandidateWriter<'_, S, B>,
    ///     target: &WorthQueryApplicationEffectEntity<S, F::Entity>,
    ///     field: F,
    ///     value: F::Value,
    /// ) {
    ///     let _ = writer.write_field(target, field, value);
    /// }
    /// ```
    #[inline(always)]
    pub fn write_field<Entity, Aspect, Field, Value>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Value,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<
            Binding::Operation,
        >,
    {
        self.candidate.write_field(target, field, value)
    }

    /// Writes or clears one optional field using the same observed target and
    /// effect authority as every other handler-authored effect.
    /// Requires a write declaration for the selection's marker.
    ///
    /// ```compile_fail,E0277
    /// use worth_query_execution_query::facade::primary_graph::{CandidateWriter, WorthQueryApplicationEffectEntity};
    /// use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
    /// use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
    /// use worth_query_declaration::facade::application_schema::ApplicationSchema;
    /// fn write<S: ApplicationSchema, B: ApplicationMutationBinding<S>, F: RecordSelection>(
    ///     writer: &mut CandidateWriter<'_, S, B>,
    ///     target: &WorthQueryApplicationEffectEntity<S, F::Entity>,
    ///     field: F,
    ///     value: Option<F::Value>,
    /// ) {
    ///     let _ = writer.write_optional_field(target, field, value);
    /// }
    /// ```
    ///
    /// ```no_run
    /// use worth_query_execution_query::facade::primary_graph::{CandidateWriter, WorthQueryApplicationEffectEntity};
    /// use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
    /// use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
    /// use worth_query_declaration::facade::application_schema::ApplicationSchema;
    /// fn write<S: ApplicationSchema, B: ApplicationMutationBinding<S>, F: RecordSelection>(
    ///     writer: &mut CandidateWriter<'_, S, B>,
    ///     target: &WorthQueryApplicationEffectEntity<S, F::Entity>,
    ///     field: F,
    ///     value: Option<F::Value>,
    ///     required: F::Value,
    /// )
    /// where F::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<B::Operation>,
    /// {
    ///     let _ = writer.write_optional_field(target, field, value);
    ///     let _ = writer.write_field(target, field, required);
    /// }
    /// ```
    #[inline(always)]
    pub fn write_optional_field<Entity, Aspect, Field, Value>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Option<Value>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<
            Binding::Operation,
        >,
    {
        self.candidate.write_optional_field(target, field, value)
    }

    /// Initializes a scalar optional field on a newly created target.
    /// A value of `None` leaves the field absent.
    #[inline(always)]
    pub fn initialize_optional_field<Entity, Aspect, Field, Value>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Option<Value>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Entity: OperationCreates<Binding::Operation>,
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
    {
        self.candidate
            .initialize_optional_field(target, field, value)
    }

    /// Initializes a field on a newly created target or writes it on an observed target.
    #[inline(always)]
    pub fn upsert_field<Entity, Aspect, Field, Value>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Value,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<
            Binding::Operation,
        >,
    {
        self.candidate.upsert_field(target, field, value)
    }

    /// Sets or clears a scalar optional field on a newly created or observed target.
    ///
    /// Choose the target once, then write the required and optional fields
    /// under the same action declaration.
    ///
    /// ```ignore
    /// writer.upsert_field(&target, EntryRow::WRITABLE_COLS.title, title)?;
    /// writer.upsert_optional_field(&target, EntryRow::WRITABLE_COLS.alias, alias)?;
    /// ```
    #[inline(always)]
    pub fn upsert_optional_field<Entity, Aspect, Field, Value>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Option<Value>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<
            Binding::Operation,
        >,
    {
        self.candidate.upsert_optional_field(target, field, value)
    }

    #[inline(always)]
    pub fn link<Relation, From, To>(
        &mut self,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        key: impl Into<String>,
        from: &WorthQueryApplicationEffectEntity<Schema, From>,
        to: &WorthQueryApplicationEffectEntity<Schema, To>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Relation: OperationLinks<Binding::Operation>,
    {
        self.candidate.link(relation, key, from, to)
    }

    /// Deletes an existing target observed through `DecisionReader::entity`.
    pub fn delete_entity<Entity>(
        &mut self,
        entity: ApplicationEntityRef<Schema, Entity>,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Entity: OperationDeletes<Binding::Operation>,
    {
        self.candidate.delete_entity(entity, target)
    }

    pub fn emit<Effect, Payload>(
        &mut self,
        effect: ApplicationEffectRef<Schema, Effect, Payload>,
        payload: Payload,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Effect: ApplicationEffectMarkerIdentity<Schema> + OperationEmits<Binding::Operation>,
        Effect::PayloadBinding: ApplicationStructuredValueBinding<Value = Payload>,
        Payload: Send + Sync + 'static,
    {
        self.candidate.emit(effect, payload)
    }

    pub fn emit_external<Effect, Payload>(
        &mut self,
        effect: ApplicationEffectRef<Schema, Effect, Payload>,
        payload: Payload,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Effect: ApplicationEffectMarkerIdentity<Schema> + OperationEmits<Binding::Operation>,
        Effect::PayloadBinding: ApplicationExternalEffectBinding<Value = Payload>,
        Payload: Send + Sync + 'static,
    {
        self.candidate.emit_external(effect, payload)
    }
}
