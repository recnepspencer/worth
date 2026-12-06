//! Typed optional field shell; concrete patch semantics belong to the effect core.
use super::{WorthQueryApplicationEffectEntity, WorthQueryApplicationEffectProgramBuilder};
use crate::domain_computation::primary_graph::application_attempt::effect_program::EffectEntityBorrowedExt;
use crate::domain_computation::primary_graph::value_decode::{FieldEncoder, ScalarFieldEncoder};
use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, OperationCreates, OperationWrites,
};
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;
impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgramBuilder<Schema, Operation, Input, Scope>
{
    /// Authors an exact presence change for an installed optional field.
    /// `Some(value)` preserves even empty or zero values; `None` clears the
    /// field. The field must remain an admitted decision read so absence or
    /// value drift participates in compare-and-commit currentness.
    /// Requires a write declaration for the selection's marker.
    ///
    /// ```compile_fail,E0277
    /// use worth_query_execution_attempt::facade::primary_graph::application_attempt::effect_program::{WorthQueryApplicationEffectProgramBuilder, WorthQueryApplicationEffectEntity};
    /// use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
    /// fn write<S, O, I, Scope, F: RecordSelection>(
    ///     writer: &mut WorthQueryApplicationEffectProgramBuilder<S, O, I, Scope>,
    ///     target: &WorthQueryApplicationEffectEntity<S, F::Entity>,
    ///     field: F,
    ///     value: Option<F::Value>,
    /// ) {
    ///     let _ = writer.write_optional_field(target, field, value);
    /// }
    /// ```
    ///
    /// ```no_run
    /// use worth_query_execution_attempt::facade::primary_graph::application_attempt::effect_program::{WorthQueryApplicationEffectProgramBuilder, WorthQueryApplicationEffectEntity};
    /// use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
    /// fn write<S, O, I, Scope, F: RecordSelection>(
    ///     writer: &mut WorthQueryApplicationEffectProgramBuilder<S, O, I, Scope>,
    ///     target: &WorthQueryApplicationEffectEntity<S, F::Entity>,
    ///     field: F,
    ///     value: Option<F::Value>,
    ///     required: F::Value,
    /// )
    /// where F::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<O>,
    /// {
    ///     let _ = writer.write_optional_field(target, field, value);
    ///     let _ = writer.write_field(target, field, required);
    /// }
    /// ```
    #[inline(always)]
    pub fn write_optional_field<Entity, Field>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Option<Field::Value>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Field: RecordSelection<Entity = Entity>,
        Field::WriteMarker: OperationWrites<Operation>,
    {
        let encoder = value
            .as_ref()
            .map(ScalarFieldEncoder::<Field::Binding>::new);
        self.native_effects().write_optional_field(
            target.borrowed(),
            field.identity(),
            encoder.as_ref().map(|encoder| encoder as &dyn FieldEncoder),
        )
    }

    /// Sets or leaves absent a scalar optional field on a newly created target.
    #[inline(always)]
    pub fn initialize_optional_field<Entity, Field>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Option<Field::Value>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Entity: OperationCreates<Operation>,
        Field: RecordSelection<Entity = Entity>,
    {
        let encoder = value
            .as_ref()
            .map(ScalarFieldEncoder::<Field::Binding>::new);
        self.native_effects().initialize_optional_field(
            target.borrowed(),
            field.identity(),
            encoder.as_ref().map(|encoder| encoder as &dyn FieldEncoder),
        )
    }

    /// Sets or clears a scalar optional field on a newly created or observed target.
    #[inline(always)]
    pub fn upsert_optional_field<Entity, Field>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: Field,
        value: Option<Field::Value>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Field: RecordSelection<Entity = Entity>,
        Field::WriteMarker: OperationWrites<Operation>,
    {
        let encoder = value
            .as_ref()
            .map(ScalarFieldEncoder::<Field::Binding>::new);
        self.native_effects().upsert_optional_field(
            target.borrowed(),
            field.identity(),
            encoder.as_ref().map(|encoder| encoder as &dyn FieldEncoder),
        )
    }
}
