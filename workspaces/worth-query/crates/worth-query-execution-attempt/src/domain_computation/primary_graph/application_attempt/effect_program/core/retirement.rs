//! Entity retirement checks and effect retention.
use super::*;
impl EffectCore<'_> {
    pub fn delete_at_target(
        &mut self,
        program_target: &ApplicationOperationProgramTarget,
        target: Target<'_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let ApplicationOperationProgramTarget::Delete { entity } = program_target else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                "entity retirement",
            ));
        };
        self.validate_target(target, entity)?;
        self.admit_program_target(program_target)?;
        let EntityReference::Existing(entity_id) = *target.reference else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                entity,
            ));
        };
        if self
            .field_write_positions
            .destructive_edits(self.effects, entity_id)
            .any(|(_, effect)| {
                matches!(
                    effect,
                    WorthQueryApplicationRealizedEffect::RemoveAspect { .. }
                )
            })
        {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ConflictingEffectStep,
                entity,
            ));
        }
        self.reserve_effects(1)?;
        self.field_write_positions
            .remember_destruction(entity_id, self.effects.len());
        self.effects
            .push(WorthQueryApplicationRealizedEffect::DeleteEntity { entity_id });
        Ok(())
    }
}
