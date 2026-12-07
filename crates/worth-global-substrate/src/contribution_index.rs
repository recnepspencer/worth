use std::sync::Arc;
use worth_foundational::facade::EntityId;

/// Immutable entity contributions selected by one branch head.
///
/// A fork retains the selected root. Replacing one entity copies at most
/// one path of 128 bits, even when the root is shared by many forks.
pub struct BranchContributionIndex<C> {
    root: Link<C>,
}

type Link<C> = Option<Arc<Node<C>>>;

enum Node<C> {
    Split { left: Link<C>, right: Link<C> },
    Entity(EntityId, C),
}

impl<C> Default for BranchContributionIndex<C> {
    fn default() -> Self {
        Self { root: None }
    }
}

impl<C> BranchContributionIndex<C> {
    #[must_use]
    pub fn fork(&self) -> Self {
        Self {
            root: self.root.clone(),
        }
    }

    #[must_use]
    pub fn get(&self, entity: EntityId) -> Option<&C> {
        let mut path = entity_path(entity);
        let mut node = self.root.as_deref()?;
        loop {
            match node {
                Node::Split { left, right } => {
                    node = if first_bit(path) { right } else { left }.as_deref()?;
                    path <<= 1;
                }
                Node::Entity(_, value) => return Some(value),
            }
        }
    }

    /// Applies a mapped value, or removes the contribution if it is absent.
    /// The previous selection remains available to every fork that retained it.
    pub fn replace(&mut self, entity: EntityId, contribution: Option<C>)
    where
        C: PartialEq,
    {
        if self.get(entity) == contribution.as_ref() {
            return;
        }
        let leaf = contribution.map(|value| Arc::new(Node::Entity(entity, value)));
        self.root = replace_path(&self.root, entity_path(entity), 128, leaf);
    }

    /// Maps each distinct touched entity once using its supplied delta.
    /// The input must enumerate each touched entity exactly once.
    pub fn apply_entity_deltas<D>(
        &mut self,
        deltas: impl IntoIterator<Item = (EntityId, D)>,
        mut map_entity: impl FnMut(EntityId, &D) -> Option<C>,
    ) where
        C: PartialEq,
    {
        for (entity, delta) in deltas {
            self.replace(entity, map_entity(entity, &delta));
        }
    }

    /// Visits changed entities in canonical identity order. Shared paths can
    /// be skipped without examining any of their entity contributions.
    pub fn visit_changes(
        &self,
        next: &Self,
        mut visit: impl FnMut(EntityId, Option<&C>, Option<&C>),
    ) where
        C: PartialEq,
    {
        visit_changes(&self.root, &next.root, &mut visit);
    }
}

fn entity_path(entity: EntityId) -> u128 {
    (u128::from(entity.partition_id.as_u32()) << 96)
        | (u128::from(entity.local_slot.as_u64()) << 32)
        | u128::from(entity.generation.as_u32())
}

fn first_bit(path: u128) -> bool {
    path >> 127 != 0
}

fn replace_path<C>(node: &Link<C>, path: u128, remaining: u32, leaf: Link<C>) -> Link<C> {
    if remaining == 0 {
        return leaf;
    }
    let (left, right) = children(node);
    let (left, right) = if first_bit(path) {
        (
            left.clone(),
            replace_path(right, path << 1, remaining - 1, leaf),
        )
    } else {
        (
            replace_path(left, path << 1, remaining - 1, leaf),
            right.clone(),
        )
    };
    if left.is_none() && right.is_none() {
        return None;
    }
    Some(Arc::new(Node::Split { left, right }))
}

fn children<C>(node: &Link<C>) -> (&Link<C>, &Link<C>) {
    match node.as_deref() {
        Some(Node::Split { left, right }) => (left, right),
        None => (&None, &None),
        Some(Node::Entity(..)) => unreachable!("entity contributions occupy the last level"),
    }
}

fn visit_changes<C: PartialEq>(
    before: &Link<C>,
    after: &Link<C>,
    visit: &mut impl FnMut(EntityId, Option<&C>, Option<&C>),
) {
    match (before, after) {
        (None, None) => return,
        (Some(before), Some(after)) if Arc::ptr_eq(before, after) => return,
        _ => {}
    }
    match (before.as_deref(), after.as_deref()) {
        (Some(Node::Entity(id, before)), Some(Node::Entity(_, after))) => {
            if before != after {
                visit(*id, Some(before), Some(after));
            }
        }
        (Some(Node::Entity(id, before)), None) => visit(*id, Some(before), None),
        (None, Some(Node::Entity(id, after))) => visit(*id, None, Some(after)),
        _ => {
            let (before_left, before_right) = children(before);
            let (after_left, after_right) = children(after);
            visit_changes(before_left, after_left, visit);
            visit_changes(before_right, after_right, visit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::PartitionId;

    #[test]
    fn fork_retains_the_exact_entity_selection_and_diffs_only_changed_entities() {
        let replaced = EntityId::new(PartitionId::main(), 1, 0);
        let retained = EntityId::new(PartitionId::main(), 1, 1);
        let removed = EntityId::new(PartitionId::new(1), 1, 0);
        let mut head = BranchContributionIndex::default();
        head.replace(replaced, Some(2));
        head.replace(retained, Some(3));
        head.replace(removed, Some(4));

        let fork = head.fork();
        let mut mapped = Vec::new();
        head.apply_entity_deltas([(replaced, Some(5)), (removed, None)], |id, delta| {
            mapped.push(id);
            *delta
        });
        assert_eq!(mapped, [replaced, removed]);
        let mut differences = Vec::new();
        fork.visit_changes(&head, |id, before, after| {
            differences.push((id, before.copied(), after.copied()));
        });

        assert_eq!(fork.get(replaced), Some(&2));
        assert_eq!(fork.get(removed), Some(&4));
        assert_eq!(head.get(retained), Some(&3));
        assert_eq!(head.get(removed), None);
        assert_eq!(
            differences,
            vec![(replaced, Some(2), Some(5)), (removed, Some(4), None)]
        );
    }
}
