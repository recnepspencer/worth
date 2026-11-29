//! Inspect complete disclosed component groups without any graph read or member cache.
use super::{observed_source::DeclaredComponentSelection, WorthQueryObservedResultSet};
use crate::domain_computation::primary_graph::{
    aggregate_identity::WorthQueryAggregateIdentity, component_selection::ComponentAggregateBodies,
};
use std::marker::PhantomData;
use worth_query_declaration::facade::application_query::ApplicationQueryComponentRef;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;

/// A complete Native component and its completed member rows in Native order.
pub struct WorthQueryApplicationQueryComponent<'a, Schema, Set, Row> {
    identity: WorthQueryAggregateIdentity<Schema, Set>,
    members: &'a [Row],
}
impl<Schema, Set, Row> WorthQueryApplicationQueryComponent<'_, Schema, Set, Row> {
    pub fn identity(&self) -> &WorthQueryAggregateIdentity<Schema, Set> {
        &self.identity
    }
    pub const fn members(&self) -> &[Row] {
        self.members
    }
    pub const fn len(&self) -> usize {
        self.members.len()
    }
    pub const fn is_empty(&self) -> bool {
        self.members.is_empty()
    }
}
/// One complete Of or Census slot, backed by its original Native observations.
pub struct WorthQueryApplicationQueryComponents<'a, Schema, Set, Row> {
    selected: &'a DeclaredComponentSelection,
    rows: &'a [Row],
    cohorts: &'a ComponentAggregateBodies,
    _marker: PhantomData<fn() -> (Schema, Set)>,
}
impl<Schema, Set, Row> WorthQueryApplicationQueryComponents<'_, Schema, Set, Row> {
    pub fn len(&self) -> usize {
        match self.cohorts {
            ComponentAggregateBodies::Physical(bodies) => bodies.len(),
            ComponentAggregateBodies::Derived(bodies) => bodies.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn iter(
        &self,
    ) -> impl ExactSizeIterator<Item = WorthQueryApplicationQueryComponent<'_, Schema, Set, Row>>
    {
        ComponentIter {
            cohorts: self.cohorts,
            next: 0,
            remaining: self.rows,
            binding: &self.selected.binding,
            _marker: PhantomData,
        }
    }
}
struct ComponentIter<'a, Schema, Set, Row> {
    cohorts: &'a ComponentAggregateBodies,
    next: usize,
    remaining: &'a [Row],
    binding: &'a ApplicationSchemaBindingIdentity,
    _marker: PhantomData<fn() -> (Schema, Set)>,
}
impl<'a, Schema, Set, Row> Iterator for ComponentIter<'a, Schema, Set, Row> {
    type Item = WorthQueryApplicationQueryComponent<'a, Schema, Set, Row>;
    fn next(&mut self) -> Option<Self::Item> {
        let binding = self.binding.clone();
        let (identity, count) = match self.cohorts {
            ComponentAggregateBodies::Physical(bodies) => {
                let read = bodies.get(self.next)?.native();
                (
                    WorthQueryAggregateIdentity::from_component_read(read, binding),
                    read.len(),
                )
            }
            ComponentAggregateBodies::Derived(bodies) => {
                let read = bodies.get(self.next)?.native();
                (
                    WorthQueryAggregateIdentity::from_component_read(read, binding),
                    read.len(),
                )
            }
        };
        let (members, remaining) = self.remaining.split_at(count);
        self.remaining = remaining;
        self.next += 1;
        Some(WorthQueryApplicationQueryComponent { identity, members })
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = match self.cohorts {
            ComponentAggregateBodies::Physical(bodies) => bodies.len(),
            ComponentAggregateBodies::Derived(bodies) => bodies.len(),
        } - self.next;
        (remaining, Some(remaining))
    }
}
impl<Schema, Set, Row> ExactSizeIterator for ComponentIter<'_, Schema, Set, Row> {}

pub fn inspect<'a, Schema, Query, Slot, Set, Entity, Row>(
    rows: &'a [Row],
    set: &'a WorthQueryObservedResultSet<Query>,
    reference: ApplicationQueryComponentRef<Schema, Query, Slot, Set, Entity>,
) -> Option<WorthQueryApplicationQueryComponents<'a, Schema, Set, Row>> {
    let selected = set.declared_components()?;
    if selected.meaning.as_ref() != reference.meaning() {
        return None;
    }
    let cohorts = selected.body.aggregate_bodies();
    let count = match cohorts {
        ComponentAggregateBodies::Physical(bodies) => bodies
            .iter()
            .try_fold(0usize, |count, body| count.checked_add(body.native().len())),
        ComponentAggregateBodies::Derived(bodies) => bodies
            .iter()
            .try_fold(0usize, |count, body| count.checked_add(body.native().len())),
    }?;
    if count != rows.len() {
        return None;
    }
    Some(WorthQueryApplicationQueryComponents {
        selected,
        rows,
        cohorts,
        _marker: PhantomData,
    })
}
