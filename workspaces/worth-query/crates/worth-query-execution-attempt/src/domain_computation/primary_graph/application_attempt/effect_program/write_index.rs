use std::collections::{BTreeMap, BTreeSet};

use super::WorthQueryApplicationRealizedEffect as Effect;

use worth_relational::facade::identity::EntityId;

/// Builder-local positions of authored entity edits. Effects only append
/// or change in place before finish, so a position stays valid throughout authoring.
#[derive(Clone, Default)]
pub(super) struct FieldWriteIndex {
    by_entity: BTreeMap<EntityId, EntityWritePositions>,
}

#[derive(Clone, Default)]
struct EntityWritePositions {
    fields: BTreeMap<String, usize>,
    destructive: BTreeSet<usize>,
}

impl FieldWriteIndex {
    pub(super) fn position(&self, entity: &str, entity_id: EntityId) -> Option<usize> {
        self.by_entity.get(&entity_id)?.fields.get(entity).copied()
    }

    pub(super) fn positions_for(&self, entity_id: EntityId) -> impl Iterator<Item = usize> + '_ {
        self.by_entity
            .get(&entity_id)
            .into_iter()
            .flat_map(|positions| positions.fields.values().copied())
    }

    pub(super) fn discard_suffix(&mut self, prefix: usize) {
        self.by_entity.retain(|_, positions| {
            positions.fields.retain(|_, position| *position < prefix);
            positions.destructive.split_off(&prefix);
            !positions.fields.is_empty() || !positions.destructive.is_empty()
        });
    }

    pub(super) fn remember(&mut self, entity: &str, entity_id: EntityId, position: usize) {
        let previous = self
            .by_entity
            .entry(entity_id)
            .or_default()
            .fields
            .insert(entity.to_owned(), position);
        debug_assert!(previous.is_none(), "one field effect per entity identity");
    }

    pub(super) fn remember_destruction(&mut self, entity: EntityId, position: usize) {
        self.by_entity
            .entry(entity)
            .or_default()
            .destructive
            .insert(position);
    }

    pub(super) fn destructive_edits<'a>(
        &'a self,
        effects: &'a [Effect],
        entity: EntityId,
    ) -> impl Iterator<Item = (usize, &'a Effect)> {
        self.by_entity
            .get(&entity)
            .into_iter()
            .flat_map(|positions| positions.destructive.iter())
            .map(|&position| (position, &effects[position]))
    }

    pub(super) fn aspect_removals<'a>(
        &'a self,
        effects: &'a [Effect],
        entity: EntityId,
        key: &'a worth_foundational::facade::AspectKey,
    ) -> impl Iterator<Item = usize> + 'a {
        self.destructive_edits(effects, entity)
            .filter_map(move |(position, effect)| {
                matches!(effect, Effect::RemoveAspect { contract, .. } if contract.key() == key)
                    .then_some(position)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_relational::facade::identity::PartitionId;

    #[test]
    fn positions_follow_distinct_entities_and_preserve_first_effect_order() {
        let mut index = FieldWriteIndex::default();
        for slot in 0..10_000 {
            let id = EntityId::new(PartitionId::new(1), slot, 1);
            assert_eq!(index.position("Account", id), None);
            index.remember("Account", id, slot as usize + 3);
        }
        for slot in 0..10_000 {
            let id = EntityId::new(PartitionId::new(1), slot, 1);
            assert_eq!(index.position("Account", id), Some(slot as usize + 3));
            assert_eq!(index.position("Principal", id), None);
        }
    }
}
