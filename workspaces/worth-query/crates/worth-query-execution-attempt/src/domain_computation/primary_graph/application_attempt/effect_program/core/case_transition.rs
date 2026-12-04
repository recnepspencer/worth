//! Atomic case transitions share concrete row preflight and pending-clear ownership.
use super::super::case_transition::{check_case_slots, in_cases};
use super::super::fragment::prepare_fields;
use super::WorthQueryApplicationRealizedEffect as Effect;
use super::*;
use crate::domain_computation::primary_graph::fragment_view::{ErasedCandidate, FragmentDenial};
use std::collections::BTreeMap;
use worth_foundational::facade::{AbsenceLaw, AspectKey, AspectShape, PortableAspectContractBasis};
use worth_query_declaration::facade::application_schema::fragment::{
    AspectDefinition, GroupDefinition,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Denial;
use worth_query_installation::facade::ApplicationOperationProgramTarget as TargetKind;
impl EffectCore<'_> {
    pub fn write_case_record(
        &mut self,
        target: &ErasedCandidate,
        selected: &AspectDefinition,
        group: &GroupDefinition,
        cases: &[&AspectDefinition],
        fields: BTreeMap<String, AspectValue>,
    ) -> Result<(), FragmentDenial> {
        let native = target.borrowed();
        self.validate_target(native, selected.entity())?;
        let prepared = prepare_fields(selected, fields)?;
        let siblings: Vec<_> = cases
            .iter()
            .copied()
            .filter(|case| case.name() != selected.name())
            .collect();
        for sibling in &siblings {
            self.admit_program_target(&TargetKind::RemoveAspect {
                entity: sibling.entity().to_owned(),
                aspect: sibling.name().to_owned(),
            })?;
        }
        if let EntityReference::Existing(id) = *native.reference {
            let group = group.marker();
            let old_slots = self
                .case_transitions
                .get(&id)
                .and_then(|groups| groups.get(&group))
                .cloned();
            let owned = old_slots.as_deref().unwrap_or(&[]);
            check_case_slots(
                self.effects,
                id,
                selected.entity(),
                cases,
                owned,
                self.field_write_positions
                    .destructive_edits(self.effects, id),
            )?;
            self.preflight_record(native, selected, owned)?;
            let removals = siblings
                .iter()
                .map(|sibling| self.prepare_case_clear(id, sibling))
                .collect::<Result<Vec<_>, _>>()?;
            let mut fresh_slots = Vec::new();
            if let Some(slots) = &old_slots {
                if slots.len() != removals.len() {
                    return Err(Denial::new(Kind::ConflictingEffectStep, selected.path()).into());
                }
            } else {
                fresh_slots
                    .try_reserve(removals.len())
                    .map_err(|_| Denial::new(Kind::AllocationDenied, selected.path()))?;
                for offset in 0..removals.len() {
                    fresh_slots.push(
                        self.effects
                            .len()
                            .checked_add(offset)
                            .ok_or_else(|| Denial::new(Kind::AllocationDenied, selected.path()))?,
                    );
                }
            }
            self.reserve_effects(if old_slots.is_some() {
                1
            } else {
                siblings.len().saturating_add(1)
            })?;
            self.clear_pending_case_fields(id, cases);
            if let Some(slots) = old_slots {
                for (slot, removal) in slots.into_iter().zip(removals) {
                    self.revise_effect(slot);
                    self.effects[slot] = removal;
                }
            } else {
                for &slot in &fresh_slots {
                    self.field_write_positions.remember_destruction(id, slot);
                }
                self.effects.extend(removals);
                self.case_transitions
                    .entry(id)
                    .or_default()
                    .insert(group, fresh_slots);
            }
            for (field, value) in prepared {
                self.write_prepared_record_field(native, field, value)?;
            }
        } else {
            self.preflight_record(native, selected, &[])?;
            let index = native
                .created_effect
                .ok_or_else(|| Denial::new(Kind::ForeignEffectTarget, selected.path()))?;
            self.revise_effect(index);
            let Some(Effect::CreateEntity { fields, .. }) = self.effects.get_mut(index) else {
                return Err(Denial::new(Kind::ForeignEffectTarget, selected.path()).into());
            };
            fields.retain(|field, _| !in_cases(field, cases));
            for (field, value) in prepared {
                self.write_prepared_record_field(native, field, value)?;
            }
        }
        Ok(())
    }

    fn prepare_case_clear(
        &self,
        id: EntityId,
        aspect: &AspectDefinition,
    ) -> Result<Effect, Denial> {
        let key = AspectKey::new(aspect.name())
            .ok_or_else(|| Denial::new(Kind::UndeclaredEffect, aspect.path()))?;
        let contract = self
            .layout
            .aspect_contract(aspect.entity(), &key)
            .ok_or_else(|| Denial::new(Kind::UndeclaredEffect, aspect.path()))?;
        if contract.absence() != AbsenceLaw::Optional {
            return Err(Denial::new(Kind::UndeclaredEffect, aspect.path()));
        }
        let AspectShape::Struct(shape) = contract.shape() else {
            return Err(Denial::new(Kind::UndeclaredEffect, aspect.path()));
        };
        if shape.fields().is_empty() {
            return Err(Denial::new(Kind::UndeclaredEffect, aspect.path()));
        }
        let mut fields = Vec::new();
        fields
            .try_reserve(shape.fields().len())
            .map_err(|_| Denial::new(Kind::AllocationDenied, aspect.path()))?;
        for field in shape.fields() {
            let locator =
                self.field_locator(aspect.entity(), aspect.name(), field.key().as_str())?;
            self.require_field_observation(id, &locator)?;
            fields.push(locator);
        }
        Ok(Effect::RemoveAspect {
            entity: aspect.entity().to_owned(),
            entity_id: id,
            contract: PortableAspectContractBasis::from_contract(contract),
            fields,
        })
    }

    fn clear_pending_case_fields(&mut self, id: EntityId, cases: &[&AspectDefinition]) {
        for position in self.field_write_positions.positions_for(id) {
            self.savepoints
                .effect_changed(position, &self.effects[position]);
            let effect = &mut self.effects[position];
            match effect {
                Effect::UpdateEntity { fields, .. } => {
                    fields.retain(|field, _| !in_cases(field, cases));
                }
                Effect::PatchEntityFields { fields, .. } => {
                    fields.retain(|field, _| !in_cases(field, cases));
                }
                _ => {}
            }
        }
    }
}
