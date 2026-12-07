use super::branch_key_membership::{BranchKeyMembership, EntityContributionChange};
use super::{BranchContributionIndex, ReachabilityDenial};
use std::collections::HashSet;
use std::hash::Hash;
use worth_foundational::facade::EntityId;

/// The immutable entity and key roots selected by one branch head.
/// Forking shares both roots, so a fork costs one pointer copy per root.
pub struct BranchSelection<K, C> {
    entities: BranchContributionIndex<(K, C)>,
    membership: BranchKeyMembership<K, C>,
}

impl<K, C> Default for BranchSelection<K, C> {
    fn default() -> Self {
        Self {
            entities: BranchContributionIndex::default(),
            membership: BranchKeyMembership::default(),
        }
    }
}

/// A successor selection with the exact keys its change touched.
pub struct SelectionPlan<K, C> {
    pub next: BranchSelection<K, C>,
    /// Keys the branch newly references.
    pub added: Vec<K>,
    /// Keys the branch no longer references.
    pub removed: Vec<K>,
    /// Keys whose reducer input changed, membership changes included.
    pub changed: HashSet<K>,
}

impl<K: Clone + Eq + Hash, C: Clone + PartialEq> BranchSelection<K, C> {
    #[must_use]
    pub fn fork(&self) -> Self {
        Self {
            entities: self.entities.fork(),
            membership: self.membership.fork(),
        }
    }

    pub fn get(&self, entity: EntityId) -> Option<&(K, C)> {
        self.entities.get(entity)
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.membership.keys()
    }

    pub fn contributions(&self, key: &K) -> &[(EntityId, C)] {
        self.membership.contributions(key)
    }

    /// Maps each touched entity once and plans the successor selection.
    /// The input must enumerate each touched entity exactly once.
    pub fn plan_entity_deltas<D>(
        &self,
        deltas: impl IntoIterator<Item = (EntityId, D)>,
        map_entity: impl FnMut(EntityId, &D) -> Option<(K, C)>,
    ) -> Result<SelectionPlan<K, C>, ReachabilityDenial> {
        let mut next = self.entities.fork();
        next.apply_entity_deltas(deltas, map_entity);
        self.plan_entities(next)
    }

    /// Plans a move to another retained selection without mapping entities.
    pub fn plan_selection(
        &self,
        selected: &Self,
    ) -> Result<SelectionPlan<K, C>, ReachabilityDenial> {
        self.plan_entities(selected.entities.fork())
    }

    fn plan_entities(
        &self,
        next: BranchContributionIndex<(K, C)>,
    ) -> Result<SelectionPlan<K, C>, ReachabilityDenial> {
        let mut changes: Vec<EntityContributionChange<K, C>> = Vec::new();
        let mut changed = HashSet::new();
        self.entities.visit_changes(&next, |entity, before, after| {
            changed.extend(before.map(|(key, _)| key.clone()));
            changed.extend(after.map(|(key, _)| key.clone()));
            changes.push((entity, before.cloned(), after.cloned()));
        });
        let membership = self.membership.plan(changes)?;
        Ok(SelectionPlan {
            next: Self {
                entities: next,
                membership: membership.next,
            },
            added: membership.added,
            removed: membership.removed,
            changed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::PartitionId;

    fn entity(slot: u64) -> EntityId {
        EntityId::new(PartitionId::main(), slot, 0)
    }

    #[test]
    fn selecting_a_retained_head_reverses_memberships_without_remapping() {
        let empty = BranchSelection::default();
        let populated = empty
            .plan_entity_deltas([(entity(1), 1)], |_, value| Some(("key", *value)))
            .unwrap();
        assert_eq!(populated.added, vec!["key"]);
        let populated = populated.next;

        let undo = populated.plan_selection(&empty).unwrap();
        assert_eq!(undo.removed, vec!["key"]);
        assert_eq!(undo.next.get(entity(1)), None);
        let redo = undo.next.plan_selection(&populated).unwrap();
        assert_eq!(redo.added, vec!["key"]);
        assert_eq!(redo.next.get(entity(1)), Some(&("key", 1)));
    }

    #[test]
    fn a_value_change_under_one_key_changes_the_reducer_input_only() {
        let first = BranchSelection::default()
            .plan_entity_deltas([(entity(1), 7)], |_, value| Some(("key", *value)))
            .unwrap()
            .next;
        let changed = first
            .plan_entity_deltas([(entity(1), 9)], |_, value| Some(("key", *value)))
            .unwrap();
        assert!(changed.added.is_empty() && changed.removed.is_empty());
        assert_eq!(changed.changed, HashSet::from(["key"]));
        assert_eq!(changed.next.contributions(&"key"), &[(entity(1), 9)]);
        assert_eq!(first.contributions(&"key"), &[(entity(1), 7)]);
    }
}
