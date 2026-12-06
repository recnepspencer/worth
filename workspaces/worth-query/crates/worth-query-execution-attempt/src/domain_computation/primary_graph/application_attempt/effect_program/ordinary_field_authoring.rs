use super::WorthQueryApplicationEffectEntity;
use super::WorthQueryApplicationEffectProgramBuilder;
use crate::domain_computation::primary_graph::application_attempt::effect_program::EffectEntityBorrowedExt;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgramBuilder<Schema, Operation, Input, Scope>
{
    /// Initializes a new target or writes an observed target using its declared column.
    #[inline(always)]
    pub fn upsert_field<Entity, Field>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Field::Value,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
        >,
        Field::WriteMarker:
            worth_query_declaration::facade::application_schema::OperationWrites<Operation>,
    {
        self.native_effects().upsert_field(
            target.borrowed(),
            field.identity(),
            &crate::domain_computation::primary_graph::value_decode::ScalarFieldEncoder::<
                Field::Binding,
            >::new(&value),
        )
    }

    /// Requires a write declaration for the selection's marker.
    ///
    /// ```compile_fail,E0277
    /// use worth_query_execution_attempt::facade::primary_graph::application_attempt::effect_program::{WorthQueryApplicationEffectProgramBuilder, WorthQueryApplicationEffectEntity};
    /// use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
    /// fn write<S, O, I, Scope, F: RecordSelection>(
    ///     writer: &mut WorthQueryApplicationEffectProgramBuilder<S, O, I, Scope>,
    ///     target: &WorthQueryApplicationEffectEntity<S, F::Entity>,
    ///     field: F,
    ///     value: F::Value,
    /// ) {
    ///     let _ = writer.write_field(target, field, value);
    /// }
    /// ```
    #[inline(always)]
    pub fn write_field<Entity, Field>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Field::Value,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
        >,
        Field::WriteMarker:
            worth_query_declaration::facade::application_schema::OperationWrites<Operation>,
    {
        self.native_effects().write_field(
            target.borrowed(),
            field.identity(),
            &crate::domain_computation::primary_graph::value_decode::ScalarFieldEncoder::<
                Field::Binding,
            >::new(&value),
        )
    }
}
