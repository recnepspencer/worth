//! Keys sharing one tree entry, as an entity's fields share its bundle: a
//! source laid out in shared entries tracks every key on its own, so a
//! write to one field of an entry wakes only that field's readers, a field
//! appearing or vanishing wakes them too, and an entry holds and produces
//! any number of fields with no cap. A scan of one field across entries
//! reads that field's producers alone, so a rollup may sit in the range it
//! rolls up.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree, Stamped};
use worth_signal::{Batch, Graph, NodeId, Reads, RowChange, Signal, SourceId, SourceLayout};

use crate::{serial, stamp};

/// A field of an entity; field `0` names the entity's entry.
type Field = (u64, u32);

/// One entity's fields, each with the commit that last wrote it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Bundle {
    fields: BTreeMap<u32, (i64, Stamp)>,
}

impl Stamped for Bundle {
    fn stamp(&self) -> Stamp {
        let newest = self.fields.values().map(|(_, at)| *at).max();
        newest.unwrap_or(Stamp::ZERO)
    }
}

type BundleGraph = Graph<Field, i64, Bundle>;
type Bundles = PTree<Field, Bundle, CountAndMaxStamp, HeapNodeStore>;
type BundleReads<'g> = Reads<'g, Field, i64, Bundle>;

fn layout() -> SourceLayout<Field, Bundle> {
    SourceLayout::shared(
        |(entity, _)| (*entity, 0),
        |bundle, (_, field)| bundle.fields.get(field).map(|(_, at)| *at),
        |(_, like), (_, field)| like == field,
    )
}

/// The rows of one source and the graph reading them.
struct Store {
    graph: BundleGraph,
    rows: Bundles,
    source: SourceId,
}

impl Store {
    fn new() -> Self {
        let mut graph = BundleGraph::new();
        let rows: Bundles = PTree::new(HeapNodeStore::new());
        let source = graph
            .add_source_with(rows.clone(), layout())
            .expect("source");
        Self {
            graph,
            rows,
            source,
        }
    }

    /// Commits `writes` to entity `entity` at `seq`: `Some` writes a field,
    /// `None` removes it, and an entity left with no field is removed.
    fn commit(&mut self, seq: u64, entity: u64, writes: &[(u32, Option<i64>)]) -> Vec<NodeId> {
        let at = stamp(seq);
        let mut bundle = self
            .rows
            .get(&(entity, 0))
            .expect("get")
            .map_or_else(Bundle::default, |b| b.clone());
        let mut changes = Vec::new();
        for (field, value) in writes {
            let key = (entity, *field);
            match value {
                Some(value) => {
                    bundle.fields.insert(*field, (*value, at));
                    changes.push(RowChange::Written { key });
                }
                None => {
                    bundle.fields.remove(field);
                    changes.push(RowChange::Removed { key });
                }
            }
        }
        let edit = match bundle.fields.is_empty() {
            true => Edit::Remove((entity, 0)),
            false => Edit::Put((entity, 0), bundle),
        };
        self.rows = self.rows.edit_batch([edit]).expect("edit");
        let mut batch = Batch::new();
        batch.rows(self.source, self.rows.clone(), changes);
        let invalidation = self.graph.commit(at, batch).expect("commit");
        invalidation.entered().to_vec()
    }

    /// A node reading `field` of entity `entity`, `-1` when absent.
    fn reader(&mut self, entity: u64, field: u32, runs: &Arc<AtomicUsize>) -> NodeId {
        let source = self.source;
        let runs = Arc::clone(runs);
        let reader = Signal::derive(move |reads: &mut BundleReads| {
            runs.fetch_add(1, Ordering::Relaxed);
            Ok(value_of(
                reads.row(source, &(entity, field))?.as_deref(),
                field,
            ))
        });
        self.graph.add(reader).expect("reader")
    }
}

fn value_of(bundle: Option<&Bundle>, field: u32) -> i64 {
    bundle
        .and_then(|bundle| bundle.fields.get(&field))
        .map_or(-1, |(value, _)| *value)
}

/// What a producer of a field shows its readers: a bundle of that field.
fn produced(value: &i64, at: Stamp) -> Option<Bundle> {
    Some(Bundle {
        fields: BTreeMap::from([(u32::MAX, (*value, at))]),
    })
}

#[test]
fn a_reader_wakes_for_its_own_field_alone_among_fields_sharing_its_entry() {
    let mut store = Store::new();
    store.commit(1, 5, &[(1, Some(10)), (2, Some(20))]);
    let runs = Arc::new(AtomicUsize::new(0));
    let reader = store.reader(5, 1, &runs);
    store.graph.settle_eager(&serial()).expect("settle");

    assert!(store.commit(2, 5, &[(2, Some(21))]).is_empty());
    assert_eq!(store.commit(3, 5, &[(1, Some(11))]), [reader]);
    store.graph.settle_eager(&serial()).expect("settle");
    // The field vanishing from an entry that stays wakes its reader.
    assert_eq!(store.commit(4, 5, &[(1, None)]), [reader]);
    assert_eq!(store.graph.get(reader, &serial()).expect("get"), Some(&-1));
    assert!(store.commit(5, 5, &[(3, Some(30))]).is_empty());
    assert_eq!(store.commit(6, 5, &[(1, Some(12))]), [reader]);
    assert_eq!(store.graph.get(reader, &serial()).expect("get"), Some(&12));
    // The whole entry going takes the field with it.
    assert_eq!(
        store.commit(7, 5, &[(1, None), (2, None), (3, None)]),
        [reader]
    );
    assert_eq!(store.graph.get(reader, &serial()).expect("get"), Some(&-1));
}

#[test]
fn a_field_write_visits_only_its_readers_among_a_thousand_sharing_an_entry() {
    let mut store = Store::new();
    store.commit(1, 7, &[(1, Some(1)), (2, Some(2))]);
    let runs = Arc::new(AtomicUsize::new(0));
    let mut pricers = Vec::new();
    for at in 0..1000 {
        let field = if at % 20 == 0 { 1 } else { 2 };
        let node = store.reader(7, field, &runs);
        if field == 1 {
            pricers.push(node);
        }
    }
    store.graph.settle_eager(&serial()).expect("settle");
    let at = stamp(2);
    let mut bundle = store
        .rows
        .get(&(7, 0))
        .expect("get")
        .expect("bundle")
        .clone();
    bundle.fields.insert(1, (3, at));
    store.rows = store
        .rows
        .edit_batch([Edit::Put((7, 0), bundle)])
        .expect("edit");
    let mut batch = Batch::new();
    batch.rows(
        store.source,
        store.rows.clone(),
        [RowChange::Written { key: (7, 1) }],
    );
    let invalidation = store.graph.commit(at, batch).expect("commit");
    assert_eq!(invalidation.entered(), pricers);
    // One reverse-index visit per price reader; the 950 others cost nothing.
    assert_eq!(invalidation.cost().index(), 50);
    let report = store.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.evaluated(), 50);
}

#[test]
fn three_hundred_fields_of_one_entry_are_read_and_produced_with_no_cap() {
    const STORED: u32 = 150;
    const FIELDS: u32 = 2 * STORED;
    let mut store = Store::new();
    let stored: Vec<_> = (1..=STORED)
        .map(|field| (field, Some(i64::from(field))))
        .collect();
    store.commit(1, 1, &stored);
    // Each produced field doubles the stored field it mirrors, inside the
    // same entry.
    let source = store.source;
    for field in STORED + 1..=FIELDS {
        let mirrored = field - STORED;
        let derived = Signal::derive(move |reads: &mut BundleReads| {
            Ok(value_of(reads.row(source, &(1, mirrored))?.as_deref(), mirrored) * 2)
        });
        store
            .graph
            .add(derived.produces(source, (1, field), produced))
            .expect("producer");
    }
    let runs = Arc::new(AtomicUsize::new(0));
    let readers: Vec<NodeId> = (1..=FIELDS)
        .map(|field| {
            let counter = Arc::clone(&runs);
            let reader = Signal::derive(move |reads: &mut BundleReads| {
                counter.fetch_add(1, Ordering::Relaxed);
                // A produced field's row holds its producer's output alone.
                let part = if field <= STORED { field } else { u32::MAX };
                Ok(value_of(reads.row(source, &(1, field))?.as_deref(), part))
            });
            store.graph.add(reader).expect("reader")
        })
        .collect();
    store.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(store.graph.peek(readers[6]).expect("peek"), Some(&7));
    assert_eq!(store.graph.peek(readers[156]).expect("peek"), Some(&14));
    runs.store(0, Ordering::Relaxed);

    store.commit(2, 1, &[(7, Some(70))]);
    let report = store.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        report.evaluated(),
        3,
        "field 7's reader, its producer and that producer's reader"
    );
    assert_eq!(runs.load(Ordering::Relaxed), 2);
    assert_eq!(store.graph.peek(readers[156]).expect("peek"), Some(&140));
}

/// Declares on `graph` over `source` a rollup producing field 2 of entity 1
/// as the sum of field 1 across entities 1 to 10, and one producing field
/// 3 of entity 2 as the sum of field 2 across the same entities: each sits
/// inside the range it scans, beside the other's output.
fn rollups(graph: &mut BundleGraph, source: SourceId) -> (NodeId, NodeId) {
    let sum = move |reads: &mut BundleReads, field: u32| {
        let mut total = 0;
        reads.scan_part(
            source,
            &(1, 0)..=&(10, u32::MAX),
            &(0, field),
            |key, row| {
                // An entry shows its stored field; a produced key, its output.
                let part = if key.1 == field { u32::MAX } else { field };
                total += value_of(Some(row), part).max(0);
            },
        )?;
        Ok(total)
    };
    let first = Signal::derive(move |reads: &mut BundleReads| sum(reads, 1));
    let second = Signal::derive(move |reads: &mut BundleReads| sum(reads, 2));
    (
        graph
            .add(first.produces(source, (1, 2), produced))
            .expect("first"),
        graph
            .add(second.produces(source, (2, 3), produced))
            .expect("second"),
    )
}

#[test]
fn a_rollup_inside_the_range_it_scans_reads_only_its_fields_producers() {
    let mut store = Store::new();
    for entity in 1..=10 {
        store.commit(
            entity,
            entity,
            &[(1, Some(i64::try_from(entity).expect("id")))],
        );
    }
    let (first, second) = rollups(&mut store.graph, store.source);
    let report = store.graph.settle_eager(&serial()).expect("no cycle");
    assert_eq!(report.evaluated(), 2);
    assert_eq!(store.graph.peek(second).expect("peek"), Some(&55));

    store.commit(11, 4, &[(1, Some(40))]);
    let report = store.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.evaluated(), 2);
    assert_eq!(store.graph.peek(first).expect("peek"), Some(&91));
    assert_eq!(store.graph.peek(second).expect("peek"), Some(&91));

    // A plain scan reads every producer in its range, its own included.
    let source = store.source;
    let whole = Signal::derive(move |reads: &mut BundleReads| {
        Ok(
            i64::try_from(reads.scan(source, &(1, 0)..=&(10, u32::MAX), |_, _| {})?)
                .expect("count"),
        )
    });
    let looped = store.graph.add(whole.produces(source, (3, 4), produced));
    let refused = looped
        .map_err(worth_signal::StoreFault::Domain)
        .and_then(|_| store.graph.settle_eager(&serial()).map(drop));
    assert!(
        matches!(
            refused,
            Err(worth_signal::StoreFault::Domain(
                worth_signal::Error::Cycle { .. }
            ))
        ),
        "{refused:?}"
    );

    // Reopened cold, the rollups stand on what they read: none waits on a
    // producer of a field it does not scan.
    let mut live = Store::new();
    for entity in 1..=10 {
        live.commit(entity, entity, &[(1, Some(1))]);
    }
    let _rollups = rollups(&mut live.graph, live.source);
    live.graph.settle_eager(&serial()).expect("settle");
    let (mut cold, second) = reopened(&live, 10);
    assert_eq!(cold.settle_eager(&serial()).expect("settle").evaluated(), 0);
    assert_eq!(cold.peek(second).expect("peek"), Some(&10));
}

/// `live`'s rollups declared afresh over its rows at `revision` and
/// hydrated from what it settled; answers the graph and its second rollup.
fn reopened(live: &Store, revision: u64) -> (BundleGraph, NodeId) {
    let mut cold = BundleGraph::new();
    cold.commit(stamp(revision), Batch::new())
        .expect("revision");
    let source = cold
        .add_source_with(live.rows.clone(), layout())
        .expect("source");
    let (_, second) = rollups(&mut cold, source);
    cold.hydrate_settled(live.graph.export_settled())
        .expect("hydrate");
    (cold, second)
}

#[test]
fn a_write_at_a_produced_key_moves_no_range_read_over_it_but_hides_no_other_write() {
    let mut store = Store::new();
    for entity in 1..=10 {
        store.commit(entity, entity, &[(1, Some(1))]);
    }
    let (first, second) = rollups(&mut store.graph, store.source);
    store.graph.settle_eager(&serial()).expect("settle");
    // The second rollup's output written as a row is shadowed by it: the
    // first, whose range holds it, stands.
    assert!(store.commit(11, 2, &[(3, Some(99))]).is_empty());
    let (mut cold, _) = reopened(&store, 11);
    assert_eq!(cold.settle_eager(&serial()).expect("settle").evaluated(), 0);

    // A visible write in the same commit is not hidden by the shadowed one.
    store.commit(12, 2, &[(1, Some(5)), (3, Some(98))]);
    store.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(store.graph.peek(first).expect("peek"), Some(&14));

    // Nor is one an earlier commit made and no settle has yet read.
    store.commit(13, 5, &[(1, Some(9))]);
    store.commit(14, 2, &[(3, Some(97))]);
    store.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(store.graph.peek(first).expect("peek"), Some(&22));
    assert_eq!(store.graph.peek(second).expect("peek"), Some(&22));
}
