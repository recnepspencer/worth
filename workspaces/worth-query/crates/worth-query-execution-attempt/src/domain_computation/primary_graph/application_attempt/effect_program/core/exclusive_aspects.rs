//! Early authoring guards over the exact completed facts and pending effects.
use super::*;
use crate::domain_computation::primary_graph::fragment_view::FragmentDenial;
use std::collections::BTreeMap;
use worth_foundational::facade::AspectKey;
use worth_query_declaration::facade::application_schema::fragment::AspectDefinition;

use model::WorthQueryApplicationRealizedEffect as Effect;

impl EffectCore<'_> {
    pub(super) fn require_exclusive_write(
        &self,
        entity: &str,
        id: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let aspect = locator.aspect().aspect_key();
        let mut groups = self
            .layout
            .aspect_exclusion_groups(entity, aspect)
            .peekable();
        if groups.peek().is_none() {
            return Ok(());
        }
        self.require_parent_not_removed(entity, id, locator)?;
        self.require_field_observation(id, locator)?;
        // A write to the active case does not change group membership.
        if self.case_presence(entity, id, aspect) == Some(true) {
            return Ok(());
        }
        for (members, _) in groups {
            if members.iter().any(|sibling| {
                sibling != aspect && self.case_presence(entity, id, sibling) != Some(false)
            }) {
                return Err(exclusion_conflict(entity, Some(id), aspect));
            }
        }
        Ok(())
    }

    /// An edit revises the case an entity already holds; it never opens one.
    pub(super) fn require_edited_case_present(
        &self,
        definition: &AspectDefinition,
        id: EntityId,
    ) -> Result<(), FragmentDenial> {
        let aspect = AspectKey::new(definition.name()).ok_or_else(|| {
            denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                definition.path(),
            )
        })?;
        let exclusive = self
            .layout
            .aspect_exclusion_groups(definition.entity(), &aspect)
            .next()
            .is_some();
        if exclusive && self.case_presence(definition.entity(), id, &aspect) == Some(false) {
            return Err(FragmentDenial::MissingAspect {
                path: definition.path().to_owned(),
            });
        }
        Ok(())
    }

    pub(super) fn require_exclusive_initialization<'field>(
        &self,
        target: Target<'_>,
        locator: &AspectFieldLocator,
        fields: impl Iterator<Item = &'field AspectFieldLocator> + Clone,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let aspect = locator.aspect().aspect_key();
        for (members, _) in self.layout.aspect_exclusion_groups(target.entity, aspect) {
            if fields.clone().any(|field| {
                let pending = field.aspect().aspect_key();
                pending != aspect && members.contains(pending)
            }) {
                return Err(exclusion_conflict(target.entity, None, aspect));
            }
        }
        Ok(())
    }

    pub(super) fn require_exclusive_removal(
        &self,
        entity: &str,
        id: EntityId,
        aspect: &AspectKey,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        for (members, required) in self.layout.aspect_exclusion_groups(entity, aspect) {
            if required
                && self.case_presence(entity, id, aspect) != Some(false)
                && !members.iter().any(|sibling| {
                    sibling != aspect && self.case_presence(entity, id, sibling) == Some(true)
                })
            {
                return Err(exclusion_conflict(entity, Some(id), aspect));
            }
        }
        Ok(())
    }

    fn case_presence(&self, entity: &str, id: EntityId, aspect: &AspectKey) -> Option<bool> {
        if self
            .field_write_positions
            .position(entity, id)
            .is_some_and(|position| match &self.effects[position] {
                Effect::UpdateEntity { fields, .. } => fields
                    .keys()
                    .any(|field| field.aspect().aspect_key() == aspect),
                Effect::PatchEntityFields { fields, .. } => fields.iter().any(|(field, write)| {
                    field.aspect().aspect_key() == aspect && write.value.is_some()
                }),
                _ => false,
            })
        {
            return Some(true);
        }
        if self
            .field_write_positions
            .aspect_removals(self.effects, id, aspect)
            .next()
            .is_some()
        {
            return Some(false);
        }
        self.routes.aspect_presence(self.facts, id, aspect)
    }
}

fn exclusion_conflict(
    entity: &str,
    id: Option<EntityId>,
    aspect: &AspectKey,
) -> WorthQueryApplicationAttemptDenial {
    let subject = match id {
        Some(id) => format!("{entity} {id:?}.{}", aspect.as_str()),
        None => format!("{entity}.{}", aspect.as_str()),
    };
    denial(
        WorthQueryApplicationAttemptDenialKind::ConflictingEffectStep,
        format!("{subject} requires an atomic case transition"),
    )
}
