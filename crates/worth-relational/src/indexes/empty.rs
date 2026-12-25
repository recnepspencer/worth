//! Intern empty roots only within the same page store. Group bindings are
//! positional, and a text root can share only its own field and policy.

use super::{
    DenseArena, Error, GridIndex, IndexSlot, IntervalSlot, MultikeySlot, OrderedIndex, Pages,
    TextIndex,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_authz::FieldPolicy;

// The cache and constructors share the same list of slot types.
macro_rules! shared_roots {
    ($($name:ident: $variant:ident($ty:ty)),+) => {
        #[derive(Default)]
        pub(super) struct EmptySlots {
            $($name: Option<Arc<$ty>>,)+
            text: BTreeMap<(usize, bool), Arc<TextIndex>>,
        }

        impl EmptySlots {
            $(pub(super) fn $name(&mut self, pages: &Pages) -> IndexSlot {
                let root = self.$name.get_or_insert_with(|| Arc::new(<$ty>::new(pages)));
                IndexSlot::$variant(root.clone())
            })+
        }
    };
}

shared_roots!(
    ordered: Ordered(OrderedIndex),
    spatial: Spatial(GridIndex),
    arena: Arena(DenseArena),
    interval: Interval(IntervalSlot),
    multikey: Multikey(MultikeySlot)
);

impl EmptySlots {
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
