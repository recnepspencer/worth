//! Existing-field writes retain exact observation and parent-conflict requirements.
use super::*;
use worth_foundational::facade::PortableAspectContractBasis;
use worth_query_declaration::facade::application_schema::fragment::{
    ColumnPosture, RecordFieldDefinition,
};
use worth_relational::facade::transactions::AspectMutationMode;
impl EffectCore<'_> {
    pub fn upsert_field(
        &mut self,
        target: Target<'_>,
        field: ColumnIdentity,
        encoder: &dyn FieldEncoder,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        match target.reference {
            EntityReference::Created(_) => self.initialize_field(target, field, encoder),
            EntityReference::Existing(_) => self.write_field(target, field, encoder),
        }
    }

    pub fn upsert_optional_field(
        &mut self,
        target: Target<'_>,
        field: ColumnIdentity,
        encoder: Option<&dyn FieldEncoder>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        match target.reference {
            EntityReference::Created(_) => self.initialize_optional_field(target, field, encoder),
            EntityReference::Existing(_) => self.write_optional_field(target, field, encoder),
        }
    }

    pub fn write_field(
        &mut self,
        target: Target<'_>,
        field: ColumnIdentity,
        encoder: &dyn FieldEncoder,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.write_field_with(target, field, |_, _| {
            encoder.encode().map_err(|_| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::InvalidEffectValue,
                    field.field(),
                )
            })
        })
    }

    pub(super) fn write_field_with(
        &mut self,
        target: Target<'_>,
        field: ColumnIdentity,
        encode: impl FnOnce(
            EntityId,
            &AspectFieldLocator,
        ) -> Result<AspectValue, WorthQueryApplicationAttemptDenial>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let column = self.layout.record_column(field)?;
        if !column.writable() {
            return Err(self.non_writable_column_denial(field, column));
        }
        if column.within_optional_record() {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                column.path(),
            ));
        }
        self.validate_target(target, field.entity())?;
        self.admit_program_target(&ApplicationOperationProgramTarget::Write {
            entity: field.entity().to_string(),
            aspect: field.aspect().to_string(),
            field: field.field().to_string(),
        })?;
        let EntityReference::Existing(entity_id) = target.reference else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                format!(
                    "{}: use initialize_field for a newly created entity",
                    column.path()
                ),
            ));
        };
        let locator = self.field_locator(field.entity(), field.aspect(), field.field())?;
        self.require_exclusive_write(field.entity(), *entity_id, &locator)?;
        let value = encode(*entity_id, &locator)?;
        if self.layout.field_is_optional(field.entity(), &locator) {
            return self.write_optional_value(
                &worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus::new(
                    field.entity(), field.aspect(), field.field(),
                ),
                *entity_id, locator, Some(value),
            );
        }
        self.write_required_value(
            &worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus::new(
                field.entity(),
                field.aspect(),
                field.field(),
            ),
            *entity_id,
            locator,
            std::borrow::Cow::Owned(value),
        )
    }
    pub fn write_optional_field(
        &mut self,
        target: Target<'_>,
        field: ColumnIdentity,
        encoder: Option<&dyn FieldEncoder>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let column = self.layout.record_column(field)?;
        if !column.writable() {
            return Err(self.non_writable_column_denial(field, column));
        }
        if column.within_optional_record()
            || column.presence()
                != worth_query_installation::facade::ApplicationFieldPresence::Optional
        {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                column.path(),
            ));
        }
        let value = encoder
            .map(|encoder| encoder.encode())
            .transpose()
            .map_err(|_| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::InvalidEffectValue,
                    column.path(),
                )
            })?;
        self.validate_target(target, field.entity())?;
        self.admit_program_target(&ApplicationOperationProgramTarget::Write {
            entity: field.entity().to_string(),
            aspect: field.aspect().to_string(),
            field: field.field().to_string(),
        })?;
        let EntityReference::Existing(entity_id) = target.reference else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                format!(
                    "{}: use initialize_optional_field for a newly created entity",
                    column.path()
                ),
            ));
        };
        let locator = self.field_locator(field.entity(), field.aspect(), field.field())?;
        if value.is_some() {
            self.require_exclusive_write(field.entity(), *entity_id, &locator)?;
        }
        self.write_optional_value(
            &ApplicationFieldBindingLocus::new(field.entity(), field.aspect(), field.field()),
            *entity_id,
            locator,
            value,
        )
    }
    fn non_writable_column_denial(
        &self,
        field: ColumnIdentity,
        column: &RecordFieldDefinition,
    ) -> WorthQueryApplicationAttemptDenial {
        let resolve_key = column.posture() == ColumnPosture::Key
            || self
                .layout
                .field(field.entity(), field.aspect(), field.field())
                .is_some_and(|installed| installed.unique && installed.equality_queryable);
        let kind = if resolve_key {
            WorthQueryApplicationAttemptDenialKind::ImmutableKeyColumn
        } else {
            WorthQueryApplicationAttemptDenialKind::ReadOnlyColumn
        };
        denial(kind, column.path())
    }

    pub fn write_required_value(
        &mut self,
        field: &ApplicationFieldBindingLocus,
        entity_id: EntityId,
        locator: AspectFieldLocator,
        value: std::borrow::Cow<'_, AspectValue>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.record_field_write(
            field,
            entity_id,
            locator,
            Some(value.into_owned()),
            AspectMutationMode::RequirePresent,
        )?;
        Ok(())
    }

    pub fn write_optional_value(
        &mut self,
        field: &ApplicationFieldBindingLocus,
        entity_id: EntityId,
        locator: AspectFieldLocator,
        value: Option<AspectValue>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let present = value.is_some();
        let position = self.record_field_write(
            field,
            entity_id,
            locator,
            value,
            AspectMutationMode::UpsertOptionalOrNoopClear,
        )?;
        if present {
            self.retain_record_presence(field, position)?;
        }
        Ok(())
    }

    fn record_field_write(
        &mut self,
        field: &ApplicationFieldBindingLocus,
        entity_id: EntityId,
        locator: AspectFieldLocator,
        value: Option<AspectValue>,
        mode: AspectMutationMode,
    ) -> Result<usize, WorthQueryApplicationAttemptDenial> {
        self.require_parent_not_removed(field.entity(), entity_id, &locator)?;
        self.require_field_observation(entity_id, &locator)?;
        let contract = self
            .layout
            .aspect_contract(field.entity(), locator.aspect().aspect_key())
            .map(PortableAspectContractBasis::from_contract)
            .ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                    field.field(),
                )
            })?;
        let write = WorthQueryApplicationOptionalFieldWrite { contract, value };
        self.retain_field_writes(field.entity(), entity_id, mode, [(locator, write)])
    }

    pub(super) fn retain_field_writes(
        &mut self,
        entity: &str,
        entity_id: EntityId,
        mode: AspectMutationMode,
        writes: impl IntoIterator<Item = (AspectFieldLocator, WorthQueryApplicationOptionalFieldWrite)>,
    ) -> Result<usize, WorthQueryApplicationAttemptDenial> {
        let position = self.field_write_positions.position(entity, entity_id);
        self.reserve_effects(usize::from(position.is_none()))?;
        if let Some(position) = position {
            self.revise_effect(position);
            let WorthQueryApplicationRealizedEffect::PatchEntityFields {
                fields,
                mode: posture,
                ..
            } = &mut self.effects[position]
            else {
                unreachable!("field positions name only authored field patches");
            };
            if mode == AspectMutationMode::UpsertOptionalOrNoopClear {
                *posture = mode;
            }
            fields.extend(writes);
            return Ok(position);
        }
        let position = self.effects.len();
        self.effects
            .push(WorthQueryApplicationRealizedEffect::PatchEntityFields {
                entity: entity.to_owned(),
                entity_id,
                mode,
                fields: writes.into_iter().collect(),
            });
        self.field_write_positions
            .remember(entity, entity_id, position);
        Ok(position)
    }
}

impl EffectCore<'_> {
    pub fn retain_record_presence(
        &mut self,
        field: &ApplicationFieldBindingLocus,
        position: usize,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let Some(locator) = self.layout.record_presence_locator(field).cloned() else {
            return Ok(());
        };
        let contract = self
            .layout
            .aspect_contract(field.entity(), locator.aspect().aspect_key())
            .map(PortableAspectContractBasis::from_contract)
            .ok_or_else(|| {
                WorthQueryApplicationAttemptDenial::new(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                    field.field(),
                )
            })?;
        let Some(WorthQueryApplicationRealizedEffect::PatchEntityFields { fields, .. }) =
            self.effects.get_mut(position)
        else {
            return Err(WorthQueryApplicationAttemptDenial::new(
                WorthQueryApplicationAttemptDenialKind::ConflictingEffectStep,
                field.field(),
            ));
        };
        fields.insert(
            locator,
            WorthQueryApplicationOptionalFieldWrite {
                contract,
                value: Some(AspectValue::Bool(true)),
            },
        );
        Ok(())
    }
}
