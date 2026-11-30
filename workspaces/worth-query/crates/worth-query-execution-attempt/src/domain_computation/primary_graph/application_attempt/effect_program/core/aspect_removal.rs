//! Whole-aspect removal shares field closure, conflict and allocation checks.
use super::super::aspect_removal::aspect_conflict;
use super::*;
use worth_foundational::facade::{AbsenceLaw, AspectKey, AspectShape, PortableAspectContractBasis};
use worth_query_declaration::facade::application_schema::fragment::{
    AspectDefinition, FragmentCatalog,
};
impl EffectCore<'_> {
    pub fn remove_aspect(
        &mut self,
        target: Target<'_>,
        entity: &str,
        name: &str,
        installed: fn(&FragmentCatalog) -> Option<&AspectDefinition>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.layout.aspect_selection(name, installed)?;
        self.remove_installed_aspect(target, entity, name)
    }

    /// Removes an aspect whose definition the installed catalog already supplied.
    pub fn remove_installed_aspect(
        &mut self,
        target: Target<'_>,
        entity: &str,
        name: &str,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.reserve_effects(1)?;
        self.validate_target(target, entity)?;
        self.admit_program_target(&ApplicationOperationProgramTarget::RemoveAspect {
            entity: entity.into(),
            aspect: name.into(),
        })?;
        let EntityReference::Existing(id) = *target.reference else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                entity,
            ));
        };
        let key = AspectKey::new(name).ok_or_else(|| {
            denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                name,
            )
        })?;
        let contract = self.layout.aspect_contract(entity, &key).ok_or_else(|| {
            denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                name,
            )
        })?;
        if contract.absence() != AbsenceLaw::Optional {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                name,
            ));
        }
        let AspectShape::Struct(shape) = contract.shape() else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                name,
            ));
        };
        self.require_aspect_unwritten(entity, id, &key)?;
        let mut fields = Vec::new();
        fields.try_reserve(shape.fields().len()).map_err(|_| {
            denial(
                WorthQueryApplicationAttemptDenialKind::AllocationDenied,
                name,
            )
        })?;
        for field in shape.fields() {
            let locator = self.field_locator(entity, name, field.key().as_str())?;
            // Exact completed-body routes preserve every original value/absence and full generation.
            self.require_field_observation(id, &locator)?;
            fields.push(locator);
        }
        if fields.is_empty() {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                name,
            ));
        }
        self.require_exclusive_removal(entity, id, &key)?;
        let contract = PortableAspectContractBasis::from_contract(contract);
        self.field_write_positions
            .remember_destruction(id, self.effects.len());
        self.effects
            .push(model::WorthQueryApplicationRealizedEffect::RemoveAspect {
                entity: entity.into(),
                entity_id: id,
                contract,
                fields,
            });
        Ok(())
    }
    fn require_aspect_unwritten(
        &self,
        entity: &str,
        id: EntityId,
        key: &AspectKey,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        use model::WorthQueryApplicationRealizedEffect as Effect;
        let field_changed =
            self.field_write_positions
                .positions_for(id)
                .any(|position| match &self.effects[position] {
                    Effect::PatchEntityFields { fields, .. } => fields
                        .keys()
                        .any(|field| field.aspect().aspect_key() == key),
                    _ => false,
                });
        let conflict = field_changed
            || self
                .field_write_positions
                .destructive_edits(self.effects, id)
                .any(|(_, effect)| match effect {
                    Effect::RemoveAspect { contract, .. } => contract.key() == key,
                    Effect::DeleteEntity { .. } => true,
                    _ => false,
                });
        if conflict {
            Err(aspect_conflict(entity, id, key))
        } else {
            Ok(())
        }
    }
}
