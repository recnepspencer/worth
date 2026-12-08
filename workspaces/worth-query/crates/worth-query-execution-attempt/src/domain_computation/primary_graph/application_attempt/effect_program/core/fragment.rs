//! Concrete whole-row preflight and retention through the scalar effect core.
use super::super::fragment::prepare_fields;
use super::WorthQueryApplicationRealizedEffect as Effect;
use super::*;
use crate::domain_computation::primary_graph::fragment_view::{ErasedCandidate, FragmentDenial};
use std::collections::BTreeMap;
use worth_foundational::facade::PortableAspectContractBasis;
use worth_query_declaration::facade::application_schema::fragment::{
    AspectDefinition, RecordFieldDefinition, RelationDefinition,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial as Denial;
use worth_query_installation::facade::ApplicationFieldPresence;
use worth_query_installation::facade::ApplicationOperationProgramTarget as TargetKind;
use worth_relational::facade::transactions::AspectMutationMode;
impl EffectCore<'_> {
    pub fn preflight_record(
        &mut self,
        target: Target<'_>,
        definition: &AspectDefinition,
        superseded_removals: &[usize],
    ) -> Result<(), Denial> {
        self.preflight_record_fields(
            target,
            definition,
            definition.fields().iter(),
            superseded_removals,
        )
    }

    fn preflight_record_fields<'field>(
        &mut self,
        target: Target<'_>,
        definition: &AspectDefinition,
        fields: impl IntoIterator<Item = &'field RecordFieldDefinition>,
        superseded_removals: &[usize],
    ) -> Result<(), Denial> {
        self.validate_target(target, definition.entity())?;
        let created = target.created_effect;
        if created.is_some_and(|index| {
            !matches!(self.effects.get(index), Some(Effect::CreateEntity { .. }))
        }) {
            return Err(Denial::new(Kind::ForeignEffectTarget, definition.path()));
        }
        for field in fields {
            let locus = field.recipe().locus();
            if created.is_none() && !field.writable() {
                return Err(Denial::new(Kind::UndeclaredEffect, field.path()));
            }
            self.admit_program_target(&TargetKind::Write {
                entity: locus.entity().to_owned(),
                aspect: locus.aspect().to_owned(),
                field: locus.field().to_owned(),
            })?;
            let locator = self.field_locator(locus.entity(), locus.aspect(), locus.field())?;
            if let EntityReference::Existing(entity) = target.reference {
                super::super::aspect_removal::require_parent_not_removed(
                    self.field_write_positions,
                    self.effects,
                    locus.entity(),
                    *entity,
                    &locator,
                    |position| superseded_removals.contains(&position),
                )?;
                self.require_field_observation(*entity, &locator)?;
                if self
                    .layout
                    .aspect_contract(locus.entity(), locator.aspect().aspect_key())
                    .is_none()
                {
                    return Err(Denial::new(Kind::UndeclaredEffect, definition.path()));
                }
            } else if created.is_none() {
                return Err(Denial::new(Kind::ForeignEffectTarget, definition.path()));
            }
        }
        self.reserve_effects(usize::from(created.is_none()))
    }
    pub fn write_prepared_record_field(
        &mut self,
        target: Target<'_>,
        field: &RecordFieldDefinition,
        value: Option<AspectValue>,
    ) -> Result<(), Denial> {
        let locus = field.recipe().locus();
        if target.created_effect.is_some() {
            if let Some(value) = value {
                self.initialize_encoded_field(target, locus, std::borrow::Cow::Owned(value))?;
            }
            return Ok(());
        }
        let EntityReference::Existing(id) = target.reference else {
            return Err(Denial::new(Kind::ForeignEffectTarget, field.path()));
        };
        let locator = self.field_locator(locus.entity(), locus.aspect(), locus.field())?;
        if field.presence() == ApplicationFieldPresence::Optional {
            self.write_optional_value(locus, *id, locator, value)
        } else {
            let value = value.ok_or_else(|| Denial::new(Kind::InvalidEffectValue, field.path()))?;
            self.write_required_value(locus, *id, locator, std::borrow::Cow::Owned(value))
        }
    }
    pub fn edit_record(
        &mut self,
        target: &ErasedCandidate,
        definition: &AspectDefinition,
        changes: Vec<(&RecordFieldDefinition, Option<AspectValue>)>,
    ) -> Result<(), FragmentDenial> {
        if changes.is_empty() {
            return Ok(());
        }
        let native = target.borrowed();
        let EntityReference::Existing(id) = native.reference else {
            return Err(Denial::new(Kind::ForeignEffectTarget, definition.path()).into());
        };
        self.preflight_record_fields(
            native,
            definition,
            changes.iter().map(|(field, _)| *field),
            &[],
        )?;
        self.require_edited_case_present(definition, *id)?;
        let (mode, writes) = self.prepare_edit_writes(*id, changes)?;
        self.retain_field_writes(definition.entity(), *id, mode, writes)?;
        Ok(())
    }

    fn prepare_edit_writes(
        &self,
        id: EntityId,
        changes: Vec<(&RecordFieldDefinition, Option<AspectValue>)>,
    ) -> Result<
        (
            AspectMutationMode,
            BTreeMap<AspectFieldLocator, WorthQueryApplicationOptionalFieldWrite>,
        ),
        Denial,
    > {
        let mut writes = BTreeMap::new();
        let mut mode = AspectMutationMode::RequirePresent;
        for (field, value) in changes {
            let locus = field.recipe().locus();
            let locator = self.field_locator(locus.entity(), locus.aspect(), locus.field())?;
            let contract = self
                .layout
                .aspect_contract(locus.entity(), locator.aspect().aspect_key())
                .map(PortableAspectContractBasis::from_contract)
                .ok_or_else(|| Denial::new(Kind::UndeclaredEffect, field.path()))?;
            if value.is_some() {
                self.require_exclusive_write(locus.entity(), id, &locator)?;
            }
            if field.presence() == ApplicationFieldPresence::Optional {
                mode = AspectMutationMode::UpsertOptionalOrNoopClear;
                if value.is_some()
                    && let Some(presence) = self.layout.record_presence_locator(locus)
                {
                    writes.insert(
                        presence.clone(),
                        WorthQueryApplicationOptionalFieldWrite {
                            contract: contract.clone(),
                            value: Some(AspectValue::Bool(true)),
                        },
                    );
                }
            }
            writes.insert(
                locator,
                WorthQueryApplicationOptionalFieldWrite { contract, value },
            );
        }
        Ok((mode, writes))
    }

    pub fn record(
        &mut self,
        target: &ErasedCandidate,
        definition: &AspectDefinition,
        fields: BTreeMap<String, AspectValue>,
    ) -> Result<(), FragmentDenial> {
        let native = target.borrowed();
        self.preflight_record(native, definition, &[])?;
        // Resolve the complete encoded row before retaining its first effect.
        let prepared = prepare_fields(definition, fields)?;
        if let Some(index) = native.created_effect {
            let Some(Effect::CreateEntity {
                fields,
                secret_fields,
                ..
            }) = self.effects.get(index)
            else {
                return Err(Denial::new(Kind::ForeignEffectTarget, definition.path()).into());
            };
            for (field, value) in &prepared {
                if value.is_some() {
                    let locus = field.recipe().locus();
                    let locator =
                        self.field_locator(locus.entity(), locus.aspect(), locus.field())?;
                    let occupied = fields
                        .keys()
                        .chain(secret_fields.iter().flat_map(|pending| pending.keys()));
                    self.require_exclusive_initialization(native, &locator, occupied)?;
                }
            }
            self.retain_initial_fields(index, definition.path(), |field| {
                field.aspect().aspect_key().as_str() != definition.name()
            })?;
        } else if let EntityReference::Existing(id) = native.reference {
            for (field, value) in &prepared {
                if value.is_some() {
                    let locus = field.recipe().locus();
                    let locator =
                        self.field_locator(locus.entity(), locus.aspect(), locus.field())?;
                    self.require_exclusive_write(locus.entity(), *id, &locator)?;
                }
            }
        }
        for (field, value) in prepared {
            self.write_prepared_record_field(native, field, value)?;
        }
        Ok(())
    }
    pub fn link_fragment(
        &mut self,
        from: &ErasedCandidate,
        relation: &RelationDefinition,
        to: &ErasedCandidate,
    ) -> Result<(), FragmentDenial> {
        let from = from.borrowed();
        let to = to.borrowed();
        let mut key = Some(format!("fragment-link-{}", self.effects.len()));
        self.link_at_target_index(
            &TargetKind::Link {
                relation: relation.name.clone(),
                from: relation.from.clone(),
                to: relation.to.clone(),
            },
            &mut || key.take().expect("one admitted fragment key conversion"),
            from,
            to,
        )?;
        Ok(())
    }
    pub fn unlink_fragment(
        &mut self,
        from: &ErasedCandidate,
        relation: &RelationDefinition,
        to: &ErasedCandidate,
    ) -> Result<(), FragmentDenial> {
        self.unlink_at_target(
            &TargetKind::Unlink {
                relation: relation.name.clone(),
                from: relation.from.clone(),
                to: relation.to.clone(),
            },
            from.borrowed(),
            to.borrowed(),
        )?;
        Ok(())
    }
    pub fn delete_fragment(
        &mut self,
        target: &ErasedCandidate,
        entity: &str,
    ) -> Result<(), FragmentDenial> {
        self.delete_at_target(
            &TargetKind::Delete {
                entity: entity.to_owned(),
            },
            target.borrowed(),
        )?;
        Ok(())
    }
    pub fn remove_aspect_fragment(
        &mut self,
        target: &ErasedCandidate,
        definition: &AspectDefinition,
    ) -> Result<(), FragmentDenial> {
        self.remove_installed_aspect(target.borrowed(), definition.entity(), definition.name())?;
        Ok(())
    }
}
