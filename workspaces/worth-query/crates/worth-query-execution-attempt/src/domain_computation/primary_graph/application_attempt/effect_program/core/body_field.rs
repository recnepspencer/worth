//! Installed record and operation-body fields retain one effect boundary.
use super::*;
impl EffectCore<'_> {
    pub(in super::super) fn scalar_body_field_locator(
        &self,
        field: &ApplicationFieldBindingLocus,
    ) -> Result<&AspectFieldLocator, WorthQueryApplicationAttemptDenial> {
        self.layout
            .field(field.entity(), field.aspect(), field.field())
            .filter(|layout| !layout.requires_record_write)
            .map(|layout| &layout.locator)
            .ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                    field.field(),
                )
            })
    }

    pub fn write_body_value(
        &mut self,
        target: Target<'_>,
        field: &ApplicationFieldBindingLocus,
        value: std::borrow::Cow<'_, AspectValue>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.validate_target(target, field.entity())?;
        self.admit_program_target(&ApplicationOperationProgramTarget::Write {
            entity: field.entity().to_owned(),
            aspect: field.aspect().to_owned(),
            field: field.field().to_owned(),
        })?;
        let EntityReference::Existing(entity_id) = target.reference else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.field(),
            ));
        };
        let locator = self.scalar_body_field_locator(field)?.clone();
        if self.layout.field_is_optional(field.entity(), &locator) {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                field.field(),
            ));
        }
        self.require_exclusive_write(field.entity(), *entity_id, &locator)?;
        self.write_required_value(field, *entity_id, locator, value)
    }
    pub fn write_body_optional_field(
        &mut self,
        target: Target<'_>,
        field: &ApplicationFieldBindingLocus,
        value: Option<AspectValue>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.validate_target(target, field.entity())?;
        self.admit_program_target(&ApplicationOperationProgramTarget::Write {
            entity: field.entity().to_owned(),
            aspect: field.aspect().to_owned(),
            field: field.field().to_owned(),
        })?;
        let EntityReference::Existing(entity_id) = target.reference else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.field(),
            ));
        };
        let locator = self.scalar_body_field_locator(field)?.clone();
        if !self.layout.field_is_optional(field.entity(), &locator) {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                field.field(),
            ));
        }
        if value.is_some() {
            self.require_exclusive_write(field.entity(), *entity_id, &locator)?;
        }
        self.write_optional_value(field, *entity_id, locator, value)
    }
}
