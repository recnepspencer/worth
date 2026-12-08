//! Compare retained owners by exact allocation identity, pruning reused subtrees.
use super::{
    fanout::{branch_index, pages_below, span},
    node::{ColumnNode, ColumnStorage},
    SharedColumn, PAGE_LEN,
};
use crate::storage::substrate::{
    StorageAllocation, StorageAllocationVisitor, StoredValueObservation,
};

impl<T: super::StoredValue> SharedColumn<T> {
    pub fn visit_new_allocations(
        &self,
        previous: &Self,
        visitor: &mut dyn StorageAllocationVisitor,
        value: &mut dyn FnMut(
            &T::Value,
            Option<&T::Value>,
            StoredValueObservation,
            &mut dyn StorageAllocationVisitor,
        ),
    ) {
        if let Some(default) = &self.default
            && previous
                .default
                .as_ref()
                .is_none_or(|old| !old.same_storage(default))
        {
            value(
                default.value(),
                previous.default.as_ref().map(super::StoredValue::value),
                StoredValueObservation::new(default, false),
                visitor,
            );
        }
        if let Some(root) = &self.root {
            visit_node(root, self.height, 0, previous, visitor, value);
        }
    }

    pub(super) fn node_at(
        &self,
        index: usize,
        height: usize,
    ) -> Option<&StorageAllocation<ColumnNode<T>>> {
        if height > self.height || index / PAGE_LEN >= pages_below(self.height) {
            return None;
        }
        let mut current = self.root.as_ref()?;
        let mut remaining = self.height;
        while remaining > height {
            let ColumnStorage::Branch(children) = &current.storage else {
                return None;
            };
            current = children[branch_index(index, remaining)].as_ref()?;
            remaining -= 1;
        }
        Some(current)
    }
}

fn visit_node<T: super::StoredValue>(
    node: &StorageAllocation<ColumnNode<T>>,
    height: usize,
    start: usize,
    previous: &SharedColumn<T>,
    visitor: &mut dyn StorageAllocationVisitor,
    value: &mut dyn FnMut(
        &T::Value,
        Option<&T::Value>,
        StoredValueObservation,
        &mut dyn StorageAllocationVisitor,
    ),
) {
    let previous_node = previous.node_at(start, height);
    if previous_node.is_some_and(|old| old.id() == node.id()) {
        return;
    }
    let mut allocation = node.observation(false);
    allocation.bytes += node.backing_bytes();
    if !visitor.visit(allocation) {
        return;
    }
    match &node.storage {
        ColumnStorage::Page(values) => {
            for (offset, entry) in values.iter().enumerate() {
                let Some(entry) = entry else {
                    continue;
                };
                let old = previous.value_in_page(previous_node, start + offset);
                if old.is_none_or(|old| !old.same_storage(entry)) {
                    value(
                        entry.value(),
                        old.map(super::StoredValue::value),
                        StoredValueObservation::new(entry, false),
                        visitor,
                    );
                }
            }
        }
        ColumnStorage::Branch(children) => {
            for (direction, child) in children.iter().enumerate() {
                if let Some(child) = child {
                    visit_node(
                        child,
                        height - 1,
                        start + direction * span(height - 1),
                        previous,
                        visitor,
                        value,
                    );
                }
            }
        }
    }
}
