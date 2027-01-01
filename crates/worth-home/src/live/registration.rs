//! Where each query is posted, under the live registry lock: one region
//! posting per selected interval, and one per table it reads whole.
use super::{AuthorityPosture, Reader, Subscription, Watch};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use worth_id::TableId;
use worth_ptree::{HeapNodeStore, RegionEdit, RegionIndex};
use worth_relational::{RowKey, RowRegions, Schema, Selector, SelectorSource, WatchFootprint};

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
/// The posture sits in the key, so a reader's one posture costs no map.
type Groups = BTreeMap<(Reader, SelectorSource, AuthorityPosture), Tree>;

#[derive(Default)]
pub(super) struct BranchRoutes {
    pub(super) names: BTreeMap<RowKey, BTreeSet<Destination>>,
    pub(super) unrouted: BTreeSet<Destination>,
    pub(super) relations: BTreeMap<u32, BTreeSet<Destination>>,
    pub(super) groups: BTreeMap<TableId, Groups>,
    /// Queries told of any changed row of a table they read.
    pub(super) tables: BTreeMap<TableId, BTreeSet<Destination>>,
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
    ) -> Option<Self> {
        let source = selector.source(schema, table, watch)?;
        Some(Self {
            table,
            reader,
            source,
            selector,
        })
    }
}

/// Every table one query reads: those its selectors narrow, and those any
/// changed row of which concerns it. A query of no table is posted nowhere.
#[derive(Clone, Default, Eq, PartialEq)]
pub(super) struct Routes {
    names: Box<[RowKey]>,
    relations: Box<[u32]>,
    selected: Box<[Route]>,
    tables: Box<[TableId]>,
}

impl From<Route> for Routes {
    fn from(route: Route) -> Self {
        Self {
            selected: Box::new([route]),
            ..Self::default()
        }
    }
}

impl Routes {
    pub(super) fn of(schema: &Schema, reader: Reader, watch: &WatchFootprint) -> Self {
        let (mut narrowed, mut whole) = (Vec::new(), Vec::new());
        for table in watch.routed_tables().collect::<BTreeSet<_>>() {
            let selected = watch
                .selector(table)
                .filter(|_| watch.selects_only(table))
                .and_then(|s| Route::new(schema, reader, table, s.clone(), Some(watch)));
            match selected {
                Some(route) => narrowed.push(route),
                None => whole.push(table),
            }
        }
        Self {
            names: watch.name_routes().collect(),
            relations: watch
                .relations()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            selected: narrowed.into_boxed_slice(),
            tables: whole.into_boxed_slice(),
        }
    }
}

/// Watched home records, which belong to no branch.
#[derive(Default)]
pub(super) struct RecordRoutes(BTreeMap<RowKey, BTreeSet<Destination>>);

impl RecordRoutes {
    pub(super) fn replace(
        &mut self,
        id: Destination,
        old: Option<&WatchFootprint>,
        next: Option<&WatchFootprint>,
    ) {
        for record in old.into_iter().flat_map(WatchFootprint::home_records) {
            if let Some(held) = self.0.get_mut(&record) {
                held.remove(&id);
                if held.is_empty() {
                    self.0.remove(&record);
                }
            }
        }
        for record in next.into_iter().flat_map(WatchFootprint::home_records) {
            self.0.entry(record).or_default().insert(id);
        }
    }

    pub(super) fn watching(&self, record: RowKey) -> impl Iterator<Item = Destination> + '_ {
        self.0.get(&record).into_iter().flatten().copied()
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Posting<'a>(Option<&'a Routes>, AuthorityPosture);

impl<'a> Posting<'a> {
    pub(super) fn of(routes: Option<&'a Routes>, posture: AuthorityPosture) -> Self {
        Self(routes, posture)
    }
}

impl BranchRoutes {
    pub(super) fn is_empty(&self) -> bool {
        self.unrouted.is_empty()
            && self.names.is_empty()
            && self.relations.is_empty()
            && self.groups.is_empty()
            && self.tables.is_empty()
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
        match old {
            Some(Posting(Some(routes), held)) => {
                for key in &routes.names {
                    if let Some(destinations) = self.names.get_mut(key) {
                        destinations.remove(&id);
                        if destinations.is_empty() {
                            self.names.remove(key);
                        }
                    }
                }
                for kind in &routes.relations {
                    if let Some(held) = self.relations.get_mut(kind) {
                        held.remove(&id);
                        if held.is_empty() {
                            self.relations.remove(kind);
                        }
                    }
                }
                for route in &routes.selected {
                    self.retire(id, route, held);
                }
                for table in &routes.tables {
                    if let Some(whole) = self.tables.get_mut(table) {
                        whole.remove(&id);
                        if whole.is_empty() {
                            self.tables.remove(table);
                        }
                    }
                }
            }
            Some(Posting(None, _)) => {
                self.unrouted.remove(&id);
            }
            None => {}
        }
        match next {
            Some(Posting(Some(routes), held)) => {
                for &key in &routes.names {
                    self.names.entry(key).or_default().insert(id);
                }
                for &kind in &routes.relations {
                    self.relations.entry(kind).or_default().insert(id);
                }
                for route in &routes.selected {
                    self.post(id, route, held);
                }
                for &table in &routes.tables {
                    self.tables.entry(table).or_default().insert(id);
                }
            }
            Some(Posting(None, _)) => {
                self.unrouted.insert(id);
            }
            None => {}
        }
    }

    fn retire(&mut self, id: Destination, route: &Route, held: AuthorityPosture) {
        let key = (route.reader, route.source, held);
        let Some(groups) = self.groups.get_mut(&route.table) else {
            return;
        };
        if let Some(tree) = groups.get_mut(&key) {
            let regions = route.selector.regions().into_iter();
            let Ok(updated) = tree.edit_batch(regions.map(|r| RegionEdit::Remove(id, r)));
            *tree = updated;
            if tree.is_empty() {
                groups.remove(&key);
            }
        }
        if groups.is_empty() {
            self.groups.remove(&route.table);
        }
    }

    fn post(&mut self, id: Destination, route: &Route, held: AuthorityPosture) {
        let tree = self
            .groups
            .entry(route.table)
            .or_default()
            .entry((route.reader, route.source, held))
            .or_insert_with(|| Tree::new(HeapNodeStore::new()));
        let regions = route.selector.regions().into_iter();
        let Ok(updated) = tree.edit_batch(regions.map(|r| RegionEdit::Put(id, r)));
        *tree = updated;
    }

    pub(super) fn rekey(
        &mut self,
        schema: &Schema,
        (id, watch): (u64, &Watch),
        next: AuthorityPosture,
    ) {
        if watch.posture == next {
            return;
        }
        for (interest, query) in watch.interests() {
            if let Some(routes) = &query.routes(schema, watch.reader) {
                self.replace(
                    Destination {
                        watch: id,
                        interest,
                    },
                    Some(Posting::of(Some(routes), watch.posture)),
                    Some(Posting::of(Some(routes), next)),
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
