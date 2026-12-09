//! The world the subset export and hydration suites share: a small plant
//! over one row source with every kind of node the whole export judges, so
//! a subset can be compared against it node by node.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_ptree::{CountAndMaxStamp, HeapNodeStore, PTree};
use worth_signal::{AspectMask, AsyncNode, AsyncPolicy, Batch, Condition, NodeId, Reads};

use crate::{over_cells, serial, shown, stamp, Cell, CellGraph, Table};

/// Inputs `rate` and `flag`; `cell` adds row 1 to `rate`; `band` sums rows
/// 10 to 19; `sum` adds the two; `tail`, lazy, doubles `sum`; `gated`
/// triples `rate` while `flag` is set; `fetch` is async on `rate` and
/// `served` shows what it serves, so neither ever exports. `runs` counts
/// the evaluations of `cell`, `band`, `sum`, `tail` and `gated` that read
/// everything they asked for; one cut short to wait for a read is not one.
pub struct Plant {
    pub graph: CellGraph,
    pub rows: Table,
    pub rate: NodeId,
    pub flag: NodeId,
    pub cell: NodeId,
    pub band: NodeId,
    pub sum: NodeId,
    pub tail: NodeId,
    pub gated: NodeId,
    pub fetch: NodeId,
    pub served: NodeId,
    runs: Arc<AtomicU64>,
}

impl Plant {
    /// Declares the plant over `graph`, whose source starts from `rows`.
    pub fn declare(mut graph: CellGraph, rows: PTree<u64, Cell, CountAndMaxStamp>) -> Self {
        let rows = Table::over(&mut graph, rows);
        let source = rows.source;
        let runs = Arc::new(AtomicU64::new(0));
        let counted = || {
            let runs = Arc::clone(&runs);
            move || runs.fetch_add(1, Ordering::Relaxed)
        };
        let rate = graph.add_input(2).expect("rate");
        let flag = graph.add_input(1).expect("flag");
        let run = counted();
        let cell = graph
            .add(over_cells(move |reads| {
                let row = reads.row(source, &1, AspectMask::ALL)?;
                let value = row.map_or(0, |row| row.value) + reads.get(rate)?;
                run();
                Ok(value)
            }))
            .expect("cell");
        let run = counted();
        let band = graph
            .add(over_cells(move |reads| {
                let mut total = 0;
                reads.scan(source, &10..=&19, |_, row| total += row.value)?;
                run();
                Ok(total)
            }))
            .expect("band");
        let run = counted();
        let sum = graph
            .add(over_cells(move |reads| {
                let value = reads.get(cell)? + reads.get(band)?;
                run();
                Ok(value)
            }))
            .expect("sum");
        let run = counted();
        let tail = over_cells(move |reads| {
            let value = reads.get(sum)? * 2;
            run();
            Ok(value)
        });
        let tail = graph.add(tail.lazy()).expect("tail");
        let run = counted();
        let gated = over_cells(move |reads| {
            let value = reads.get(rate)? * 3;
            run();
            Ok(value)
        });
        let open = Condition::When {
            node: flag,
            holds: |flag: &i64| *flag != 0,
        };
        let gated = graph.add(gated.gated(open)).expect("gated");
        let request = move |reads: &mut Reads<'_, u64, i64, Cell>| Ok(*reads.get(rate)?);
        let fetch = graph
            .add(AsyncNode::new(AsyncPolicy::once(), request))
            .expect("fetch");
        let served = graph
            .add(over_cells(move |reads| Ok(shown(reads.serving(fetch)?))))
            .expect("served");
        Self {
            graph,
            rows,
            rate,
            flag,
            cell,
            band,
            sum,
            tail,
            gated,
            fetch,
            served,
            runs,
        }
    }

    /// A plant over 30 rows, committed at 1 and 2 and settled, `tail` read.
    pub fn exporting() -> Self {
        let mut plant = Self::declare(CellGraph::new(), PTree::new(HeapNodeStore::new()));
        for key in 0..30 {
            plant.rows.put(key, key as i64, AspectMask::ALL);
        }
        plant.rows.commit(&mut plant.graph, 1).expect("rows");
        plant.commit(2, |plant, batch| {
            batch.set(plant.rate, 5);
        });
        plant.graph.get(plant.tail, &serial()).expect("tail");
        plant.runs();
        plant
    }

    /// The same declarations rebuilt over `from`'s rows at `revision`.
    pub fn reopened(from: &Self, revision: u64) -> Self {
        let mut graph = CellGraph::new();
        graph
            .commit(stamp(revision), Batch::new())
            .expect("checkpoint");
        Self::declare(graph, from.rows.rows.clone())
    }

    /// Evaluations of the counted nodes since last asked.
    pub fn runs(&self) -> u64 {
        self.runs.swap(0, Ordering::Relaxed)
    }

    /// Commits `edit` at `seq` and settles every eager node.
    pub fn commit(&mut self, seq: u64, edit: impl FnOnce(&mut Self, &mut Batch<u64, i64, Cell>)) {
        let mut batch = Batch::new();
        edit(self, &mut batch);
        self.graph.commit(stamp(seq), batch).expect("commit");
        self.graph.settle_eager(&serial()).expect("settle");
    }

    /// The outputs of the nodes the export can carry, as last settled;
    /// `None` for one removed.
    pub fn values(&self) -> Vec<Option<i64>> {
        [
            self.rate, self.cell, self.band, self.sum, self.tail, self.gated,
        ]
        .iter()
        .map(|node| self.graph.peek(*node).ok().flatten().copied())
        .collect()
    }
}
