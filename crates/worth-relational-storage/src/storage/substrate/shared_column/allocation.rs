use super::{
    node::{ColumnNode, ColumnStorage},
    SharedColumn,
};
use crate::storage::substrate::{
    StorageAllocation, StorageAllocationVisitor, StoredValueObservation,
};
use std::ops::ControlFlow;

type ValueVisit<'v, T> = dyn FnMut(
        &<T as super::StoredValue>::Value,
        StoredValueObservation,
        &mut dyn StorageAllocationVisitor,
    ) + 'v;

type ValueSearch<'v, T> = dyn FnMut(
        &<T as super::StoredValue>::Value,
        StoredValueObservation,
        &mut dyn StorageAllocationVisitor,
    ) -> ControlFlow<()>
    + 'v;

#[derive(Clone, Copy)]
enum Order {
    OldestFirst,
    NewestFirst,
}

impl<T: super::StoredValue> SharedColumn<T> {
    /// Visits every page and element carrier in index order.
    pub fn visit_allocations(
        &self,
        ancestor_unique: bool,
        visitor: &mut dyn StorageAllocationVisitor,
        value: &mut ValueVisit<'_, T>,
    ) {
        let _ = self.walk(
            Order::OldestFirst,
            ancestor_unique,
            visitor,
            &mut |carrier, observation, visitor| {
                value(carrier, observation, visitor);
                ControlFlow::Continue(())
            },
        );
    }

    /// Visits the same pages and carriers as `visit_allocations`, highest index
    /// first, and stops at the first carrier for which `value` breaks. A search
    /// pays only for the indexes newer than the carrier that ends it.
    pub fn search_allocations_newest_first(
        &self,
        ancestor_unique: bool,
        visitor: &mut dyn StorageAllocationVisitor,
        value: &mut ValueSearch<'_, T>,
    ) -> ControlFlow<()> {
        self.walk(Order::NewestFirst, ancestor_unique, visitor, value)
    }

    fn walk(
        &self,
        order: Order,
        ancestor_unique: bool,
        visitor: &mut dyn StorageAllocationVisitor,
        value: &mut ValueSearch<'_, T>,
    ) -> ControlFlow<()> {
        let default = |visitor: &mut dyn StorageAllocationVisitor,
                       value: &mut ValueSearch<'_, T>| {
            match &self.default {
                Some(default) => value(
                    default.value(),
                    StoredValueObservation::new(default, ancestor_unique),
                    visitor,
                ),
                None => ControlFlow::Continue(()),
            }
        };
        if matches!(order, Order::OldestFirst) {
            default(visitor, value)?;
        }
        if let Some(root) = &self.root {
            walk_node(root, order, ancestor_unique, visitor, value)?;
        }
        if matches!(order, Order::NewestFirst) {
            default(visitor, value)?;
        }
        ControlFlow::Continue(())
    }
}

fn walk_node<T: super::StoredValue>(
    node: &StorageAllocation<ColumnNode<T>>,
    order: Order,
    ancestor_unique: bool,
    visitor: &mut dyn StorageAllocationVisitor,
    value: &mut ValueSearch<'_, T>,
) -> ControlFlow<()> {
    let mut allocation = node.observation(ancestor_unique);
    allocation.bytes += node.backing_bytes();
    if !visitor.visit(allocation) {
        return ControlFlow::Continue(());
    }
    let unique = allocation.unique;
    match (&node.storage, order) {
        (ColumnStorage::Page(values), Order::OldestFirst) => {
            values.iter().flatten().try_for_each(|entry| {
                value(
                    entry.value(),
                    StoredValueObservation::new(entry, unique),
                    visitor,
                )
            })
        }
        (ColumnStorage::Page(values), Order::NewestFirst) => {
            values.iter().rev().flatten().try_for_each(|entry| {
                value(
                    entry.value(),
                    StoredValueObservation::new(entry, unique),
                    visitor,
                )
            })
        }
        (ColumnStorage::Branch(children), Order::OldestFirst) => children
            .iter()
            .flatten()
            .try_for_each(|child| walk_node(child, order, unique, visitor, value)),
        (ColumnStorage::Branch(children), Order::NewestFirst) => children
            .iter()
            .rev()
            .flatten()
            .try_for_each(|child| walk_node(child, order, unique, visitor, value)),
    }
}
