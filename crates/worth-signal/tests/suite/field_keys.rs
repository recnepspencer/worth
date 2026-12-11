//! Field-level keys: a source keyed by `(entity, field)` tracks each field
//! as its own key, so a graph reads and produces any number of distinct
//! schema aspects without interning one. The interner's cap bounds only
//! aspect masks, never how many fields a key can name.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_id::{SchemaAspectId, Stamp};
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};
use worth_signal::{AspectMask, Batch, Error, FreshNode, Graph, NodeId, Reads, RowChange};

use crate::{serial, stamp, Cell};

type Field = (u64, SchemaAspectId);
type FieldGraph = Graph<Field, i64, Cell>;
type FieldRows = PTree<Field, Cell, CountAndMaxStamp, HeapNodeStore>;
type FieldReads<'g> = Reads<'g, Field, i64, Cell>;

const STORED: u32 = 150;
const FIELDS: u32 = 2 * STORED;

fn field(at: u32) -> Field {
    (1, SchemaAspectId::new(at))
}

fn cell(value: &i64, stamp: Stamp) -> Option<Cell> {
    Some(Cell {
        value: *value,
        stamp,
    })
}

fn write(rows: &FieldRows, at: u32, value: i64, seq: u64) -> (FieldRows, RowChange<Field>) {
    let edit = Edit::Put(
        field(at),
        Cell {
            value,
            stamp: stamp(seq),
        },
    );
    let rows = rows.edit_batch([edit]).expect("write");
    let change = RowChange::Written {
        key: field(at),
        aspects: AspectMask::ALL,
    };
    (rows, change)
}

#[test]
fn three_hundred_distinct_field_keys_never_reach_the_aspect_limit() {
    let mut graph = FieldGraph::new();
    let mut rows: FieldRows = PTree::new(HeapNodeStore::new());
    let source = graph.add_source(rows.clone()).expect("source");
    let mut changes = Vec::new();
    for at in 0..STORED {
        let (next, change) = write(&rows, at, i64::from(at), 1);
        rows = next;
        changes.push(change);
    }
    let mut batch = Batch::new();
    batch.rows(source, rows.clone(), changes);
    graph.commit(stamp(1), batch).expect("stored fields");
    // Each derived field is produced from the stored field it mirrors.
    for at in STORED..FIELDS {
        let stored = field(at - STORED);
        let derived = FreshNode::new(move |reads: &mut FieldReads| {
            Ok(reads
                .row(source, &stored, AspectMask::ALL)?
                .map_or(0, |row| row.value)
                * 2)
        });
        graph
            .add(derived.produces(source, field(at), cell))
            .expect("derived field");
    }
    let runs = Arc::new(AtomicUsize::new(0));
    let readers: Vec<NodeId> = (0..FIELDS)
        .map(|at| {
            let counter = Arc::clone(&runs);
            let reader = FreshNode::new(move |reads: &mut FieldReads| {
                counter.fetch_add(1, Ordering::Relaxed);
                Ok(reads
                    .row(source, &field(at), AspectMask::ALL)?
                    .map_or(-1, |row| row.value))
            });
            graph.add(reader).expect("reader")
        })
        .collect();
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(readers[7]).expect("peek"), Some(&7));
    assert_eq!(graph.peek(readers[157]).expect("peek"), Some(&14));
    runs.store(0, Ordering::Relaxed);

    let (rows, change) = write(&rows, 7, 70, 2);
    let mut batch = Batch::new();
    batch.rows(source, rows, [change]);
    graph.commit(stamp(2), batch).expect("one field");
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        report.evaluated(),
        3,
        "field 7's reader, its producer and that reader"
    );
    assert_eq!(runs.load(Ordering::Relaxed), 2);
    assert_eq!(graph.peek(readers[157]).expect("peek"), Some(&140));

    // Interning is what the cap bounds, and no field key above needed it.
    for at in 0..128 {
        graph.aspect(SchemaAspectId::new(at)).expect("interned");
    }
    let over = graph.aspect(SchemaAspectId::new(FIELDS));
    assert_eq!(over, Err(Error::AspectLimit { limit: 128 }));
}
