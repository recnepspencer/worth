//! A commit's row snapshot must agree with the changes it names: written
//! rows stamped with the commit, removed rows gone, nothing newer than the
//! commit, and no rows moved without a named change. A snapshot that
//! disagrees is refused before anything is written.

use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};
use worth_signal::{AspectMask, Batch, Error, RowChange};

use crate::{over_cells, serial, stamp, Cell, CellGraph, Table};

type Rows = PTree<u64, Cell, CountAndMaxStamp>;

/// A source with rows 0..10 at commit 1 and a node reading row 4.
fn settled() -> (CellGraph, Table) {
    let mut graph = CellGraph::new();
    let mut table = Table::new(&mut graph);
    let source = table.source;
    graph
        .add(over_cells(move |reads| {
            Ok(reads
                .row(source, &4, AspectMask::ALL)?
                .map_or(-1, |row| row.value))
        }))
        .expect("reader");
    for key in 0..10 {
        table.put(key, key as i64, AspectMask::ALL);
    }
    table.commit(&mut graph, 1).expect("commit");
    graph.settle_eager(&serial()).expect("settle");
    (graph, table)
}

fn edited(rows: &Rows, edits: Vec<Edit<u64, Cell>>) -> Rows {
    rows.edit_batch(edits).expect("edit")
}

fn cell(value: i64, seq: u64) -> Cell {
    Cell {
        value,
        stamp: stamp(seq),
    }
}

/// Commits `rows` with `changes` at commit 2; the refusal must leave the
/// graph at commit 1.
fn assert_refused(graph: &mut CellGraph, table: &Table, rows: Rows, changes: Vec<RowChange<u64>>) {
    let mut batch = Batch::new();
    batch.rows(table.source, rows, changes);
    let refused = graph.commit(stamp(2), batch);
    assert!(
        matches!(refused, Err(Error::SnapshotMismatch { source }) if source == table.source),
        "{refused:?}"
    );
    assert_eq!(graph.revision(), stamp(1));
    assert_eq!(graph.row(table.source, &4).expect("row"), Some(cell(4, 1)));
}

fn written(key: u64) -> RowChange<u64> {
    RowChange::Written {
        key,
        aspects: AspectMask::ALL,
    }
}

#[test]
fn written_row_not_stamped_with_the_commit_is_refused() {
    let (mut graph, table) = settled();
    let rows = edited(&table.rows, vec![Edit::Put(4, cell(40, 1))]);
    assert_refused(&mut graph, &table, rows, vec![written(4)]);
}

#[test]
fn removed_row_still_present_is_refused() {
    let (mut graph, table) = settled();
    let rows = edited(&table.rows, vec![Edit::Put(5, cell(50, 2))]);
    assert_refused(
        &mut graph,
        &table,
        rows,
        vec![written(5), RowChange::Removed { key: 4 }],
    );
}

#[test]
fn rows_moved_with_no_change_named_are_refused() {
    let (mut graph, table) = settled();
    let rows = edited(&table.rows, vec![Edit::Remove(4)]);
    assert_refused(&mut graph, &table, rows, Vec::new());
    let rows = edited(&table.rows, vec![Edit::Put(4, cell(40, 2))]);
    assert_refused(&mut graph, &table, rows, Vec::new());
}

#[test]
fn row_stamped_after_the_commit_is_refused_at_commit_and_source() {
    let (mut graph, table) = settled();
    let rows = edited(
        &table.rows,
        vec![Edit::Put(4, cell(40, 2)), Edit::Put(8, cell(80, 9))],
    );
    assert_refused(
        &mut graph,
        &table,
        rows.clone(),
        vec![written(4), written(8)],
    );
    let mut fresh = CellGraph::new();
    assert!(matches!(
        fresh.add_source(rows),
        Err(Error::SnapshotMismatch { .. })
    ));
    let empty = PTree::new(HeapNodeStore::new());
    assert!(fresh.add_source(empty).is_ok());
}
