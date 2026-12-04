//! Installed body effects use native target, footprint and authority checks.
use super::denial;
use super::ApplicationOperationProgramTarget;
use super::WorthQueryApplicationEffectEntity;
use super::WorthQueryApplicationEffectProgramBuilder;
use crate::domain_computation::primary_graph::application_attempt::effect_program::EffectEntityBorrowedExt;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgramBuilder<Schema, Operation, Input, Scope>
{
    pub(crate) fn reserve_body_signing_slot(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, ()>,
        spec: &worth_query_declaration::facade::application_schema::ApplicationOperationBodySigningSpec,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.refuse_savepoint_effect("deferred signing")?;
        use super::super::signed_creation::{DeferredSigningSlot, SignedCreationState};
        let field = spec.provenance();
        self.validate_target(target, field.entity())?;
        self.admit_program_target(&ApplicationOperationProgramTarget::Write {
            entity: field.entity().to_owned(),
            aspect: field.aspect().to_owned(),
            field: field.field().to_owned(),
        })?;
        let locator = self
            .native_effects()
            .scalar_body_field_locator(field)?
            .clone();
        use worth_query_execution_lineage::facade::ports::EffectEntityInternalPort as _;
        let effect = target.created_effect().ok_or_else(|| {
            denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.entity(),
            )
        })?;
        let Some(super::WorthQueryApplicationRealizedEffect::CreateEntity { fields, .. }) =
            self.authoring.effects.get(effect)
        else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.entity(),
            ));
        };
        if fields.contains_key(&locator) || self.read_set.signed_creation.is_some() {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ConflictingEffectStep,
                field.field(),
            ));
        }
        self.read_set.signed_creation = Some(SignedCreationState {
            slot: DeferredSigningSlot {
                effect,
                field: locator,
                spec: spec.clone(),
            },
            authentication: None,
            sealed: None,
        });
        Ok(())
    }

    pub(crate) fn write_body_input_field<Entity>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: &ApplicationFieldBindingLocus,
        value: AspectValue,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.write_body_value(target, field, std::borrow::Cow::Owned(value))
    }
    pub(crate) fn write_body_field<Entity>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: &ApplicationFieldBindingLocus,
        value: &AspectValue,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.write_body_value(target, field, std::borrow::Cow::Borrowed(value))
    }

    fn write_body_value<Entity>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: &ApplicationFieldBindingLocus,
        value: std::borrow::Cow<'_, AspectValue>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.native_effects()
            .write_body_value(target.borrowed(), field, value)
    }

    pub(crate) fn write_body_optional_field<Entity>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: &ApplicationFieldBindingLocus,
        value: Option<AspectValue>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.native_effects()
            .write_body_optional_field(target.borrowed(), field, value)
    }
}
