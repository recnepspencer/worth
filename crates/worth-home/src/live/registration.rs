//! One region posting per selected interval, under the live registry lock.
use super::{AuthorityPosture, Reader, Subscription, Watch};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use worth_id::TableId;
use worth_ptree::{HeapNodeStore, RegionEdit, RegionIndex};
use worth_relational::{RowRegions, Schema, Selector, SelectorSource, WatchFootprint};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Destination {
    pub(super) watch: u64,
    pub(super) interest: u64,
}

impl Subscription {
    pub(super) fn destination(&self) -> Destination {
        Destination {
            watch: self.id,
            interest: self.interest,
        }
    }
}

pub(super) type Tree = RegionIndex<RowRegions, Destination>;
pub(super) type Postures = BTreeMap<AuthorityPosture, Tree>;
type Groups = BTreeMap<(Reader, SelectorSource), Postures>;

#[derive(Default)]
pub(super) struct BranchRoutes {
    pub(super) unrouted: BTreeSet<Destination>,
    pub(super) groups: BTreeMap<TableId, Groups>,
}

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Route {
    table: TableId,
    reader: Reader,
    source: SelectorSource,
    selector: Selector,
}

impl Route {
    pub(super) fn new(
        schema: &Schema,
        reader: Reader,
        table: TableId,
        selector: Selector,
        watch: Option<&WatchFootprint>,
    ) -> Option<Box<Self>> {
        let source = selector.source(schema, table, watch)?;
        Some(Box::new(Self {
            table,
            reader,
            source,
            selector,
        }))
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Posting<'a>(Option<&'a Route>, AuthorityPosture);

impl<'a> Posting<'a> {
    pub(super) fn of(route: Option<&'a Route>, posture: AuthorityPosture) -> Self {
        Self(route, posture)
    }
}

impl BranchRoutes {
    pub(super) fn is_empty(&self) -> bool {
        self.unrouted.is_empty() && self.groups.is_empty()
    }

    pub(super) fn replace(
        &mut self,
        id: Destination,
        old: Option<Posting<'_>>,
        next: Option<Posting<'_>>,
    ) {
        if old == next {
            return;
        }
        // Retire first: two selectors may occupy the same lower bound.
        if let Some(Posting(route, held)) = old {
            if let Some(route) = route {
                let key = (route.reader, route.source);
                if let Some(groups) = self.groups.get_mut(&route.table) {
                    if let Some(postures) = groups.get_mut(&key) {
                        if let Some(tree) = postures.get_mut(&held) {
                            let Ok(updated) = tree.edit_batch(
                                route
                                    .selector
                                    .regions()
                                    .into_iter()
                                    .map(|r| RegionEdit::Remove(id, r)),
                            );
                            *tree = updated;
                            if tree.is_empty() {
                                postures.remove(&held);
                            }
                        }
                        if postures.is_empty() {
                            groups.remove(&key);
                        }
                    }
                    if groups.is_empty() {
                        self.groups.remove(&route.table);
                    }
                }
            } else {
                self.unrouted.remove(&id);
            }
        }
        if let Some(Posting(route, held)) = next {
            if let Some(route) = route {
                let tree = self
                    .groups
                    .entry(route.table)
                    .or_default()
                    .entry((route.reader, route.source))
                    .or_default()
                    .entry(held)
                    .or_insert_with(|| Tree::new(HeapNodeStore::new()));
                let Ok(updated) = tree.edit_batch(
                    route
                        .selector
                        .regions()
                        .into_iter()
                        .map(|r| RegionEdit::Put(id, r)),
                );
                *tree = updated;
            } else {
                self.unrouted.insert(id);
            }
        }
    }

    pub(super) fn rekey(&mut self, id: u64, watch: &Watch, next: AuthorityPosture) {
        if watch.posture == next {
            return;
        }
        for (interest, query) in watch.interests() {
            if let Some(route) = query.route.as_deref() {
                self.replace(
                    Destination {
                        watch: id,
                        interest,
                    },
                    Some(Posting::of(Some(route), watch.posture)),
                    Some(Posting::of(Some(route), next)),
                );
            }
        }
    }
}

/// Operator totals since open, counting query destinations per publication.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LiveDispatch {
    /// Footprints submitted for judgement.
    pub judged: u64,
    /// Destinations included because exact routing was undecidable.
    pub widened: u64,
}

/// A diagnostic reader retains only the totals, never a Home writer lease.
#[derive(Clone, Default)]
pub struct DispatchMeter(Arc<Mutex<LiveDispatch>>);

impl DispatchMeter {
    pub fn snapshot(&self) -> LiveDispatch {
        *self.0.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub(super) fn record(&self, delta: LiveDispatch) {
        let mut total = self.0.lock().unwrap_or_else(|err| err.into_inner());
        total.judged += delta.judged;
        total.widened += delta.widened;
    }
}

impl super::Home {
    pub fn dispatch_meter(&self) -> DispatchMeter {
        self.shared
            .live
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .dispatch
            .clone()
    }
}
