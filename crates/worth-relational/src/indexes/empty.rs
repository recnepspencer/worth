//! Intern empty roots only within the same page store. Group bindings are
//! positional, and a text root can share only its own field and policy.

use super::{
    DenseArena, Error, GridIndex, IndexSlot, IntervalSlot, MultikeySlot, OrderedIndex, Pages,
    TextIndex,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_authz::FieldPolicy;

#[derive(Default)]
pub(super) struct EmptySlots {
    ordered: Option<Arc<OrderedIndex>>,
    spatial: Option<Arc<GridIndex>>,
    arena: Option<Arc<DenseArena>>,
    interval: Option<Arc<IntervalSlot>>,
    multikey: Option<Arc<MultikeySlot>>,
    text: BTreeMap<(usize, bool), Arc<TextIndex>>,
}

impl EmptySlots {
    pub(super) fn ordered(&mut self, pages: &Pages) -> IndexSlot {
        IndexSlot::Ordered(
            self.ordered
                .get_or_insert_with(|| Arc::new(OrderedIndex::new(pages)))
                .clone(),
        )
    }

    pub(super) fn spatial(&mut self, pages: &Pages) -> IndexSlot {
        IndexSlot::Spatial(
            self.spatial
                .get_or_insert_with(|| Arc::new(GridIndex::new(pages)))
                .clone(),
        )
    }

    pub(super) fn arena(&mut self, pages: &Pages) -> IndexSlot {
        IndexSlot::Arena(
            self.arena
                .get_or_insert_with(|| Arc::new(DenseArena::new(pages)))
                .clone(),
        )
    }

    pub(super) fn interval(&mut self, pages: &Pages) -> IndexSlot {
        IndexSlot::Interval(
            self.interval
                .get_or_insert_with(|| Arc::new(IntervalSlot::new(pages)))
                .clone(),
        )
    }

    pub(super) fn multikey(&mut self, pages: &Pages) -> IndexSlot {
        IndexSlot::Multikey(
            self.multikey
                .get_or_insert_with(|| Arc::new(MultikeySlot::new(pages)))
                .clone(),
        )
    }

    pub(super) fn text(
        &mut self,
        pages: &Pages,
        field: usize,
        policy: FieldPolicy,
    ) -> Result<IndexSlot, Error> {
        let key = (field, policy == FieldPolicy::Sensitive);
        let index = match self.text.entry(key) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Arc::new(TextIndex::new(field, policy, pages)?))
            }
        };
        Ok(IndexSlot::Text(index.clone()))
    }
}
