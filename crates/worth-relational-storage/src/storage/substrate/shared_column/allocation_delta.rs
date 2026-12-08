//! Compare retained owners by exact allocation identity, pruning reused subtrees.
use super::{
    fanout::span,
    node::{ColumnNode, ColumnPath, ColumnStorage},
    SharedColumn,
};
use crate::storage::substrate::{
    StorageAllocation, StorageAllocationVisitor, StoredValueObservation,
};

type ValueAllocations<'a, T> =
    dyn FnMut(&T, Option<&T>, StoredValueObservation, &mut dyn StorageAllocationVisitor) + 'a;

impl<T: super::StoredValue> SharedColumn<T> {
    pub fn visit_new_allocations(
        &self,
        previous: &Self,
        visitor: &mut dyn StorageAllocationVisitor,
        value: &mut ValueAllocations<'_, T::Value>,
    ) {
        self.visit_new_backing(previous, visitor, &mut Some(value));
    }

    /// Report changed radix nodes and their arrays. The caller owns any
    /// separate payload accounting, so entries of each leaf need no reads.
    pub(in crate::internal_port::storage::substrate) fn visit_new_node_allocations(
        &self,
        previous: &Self,
        visitor: &mut dyn StorageAllocationVisitor,
    ) {
        self.visit_new_backing(previous, visitor, &mut None);
    }

    fn visit_new_backing(
        &self,
        previous: &Self,
        visitor: &mut dyn StorageAllocationVisitor,
        value: &mut Option<&mut ValueAllocations<'_, T::Value>>,
    ) {
        if let Some(value) = value.as_deref_mut()
            && let Some(default) = &self.default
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
            visit_node(
                root,
                self.height,
                0,
                previous,
                ColumnPath::root(previous, self.height),
                visitor,
                value,
            );
        }
    }
}

fn visit_node<T: super::StoredValue>(
    node: &StorageAllocation<ColumnNode<T>>,
    height: usize,
    start: usize,
    previous: &SharedColumn<T>,
    previous_path: ColumnPath<'_, T>,
    visitor: &mut dyn StorageAllocationVisitor,
    value: &mut Option<&mut ValueAllocations<'_, T::Value>>,
) {
    let previous_node = previous_path.node(height);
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
            let Some(value) = value.as_deref_mut() else {
                return;
            };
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
                        previous_path.child(height, direction),
                        visitor,
                        value,
                    );
                }
            }
        }
    }
}
