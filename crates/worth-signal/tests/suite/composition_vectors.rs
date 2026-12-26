//! Conformance with the Lean model in
//! `proofs/lean/composition/relational_signal`: each theorem's vector is
//! parsed from the model file and replayed through the production graph.
//! Range checks on the one shared tree, fail-closed storage faults and fork
//! isolation must give exactly the model's verdicts.

mod regions;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use worth_ptree::{CountAndMaxStamp, Edit, Node, NodeBody, NodeStore, PTree};
use worth_signal::{Batch, Graph, NodeId, RowChange, Signal, StoreFault};

use super::storage_faults::Injected;
use crate::{over_cells, serial, set_inputs, stamp, Cell, CellGraph, Table};

const MODEL: &str = include_str!(
    "../../../../proofs/lean/composition/relational_signal/RelationalSignalComposition.lean"
);

/// One field of a vector entry: a number, a flag or a list of tuples.
#[derive(Debug)]
enum Field {
    Number(u64),
    Flag(bool),
    List(Vec<Vec<u64>>),
}

impl Field {
    fn number(&self) -> u64 {
        match self {
            Self::Number(number) => *number,
            other @ (Self::Flag(_) | Self::List(_)) => panic!("expected a number, found {other:?}"),
        }
    }

    fn flag(&self) -> bool {
        match self {
            Self::Flag(flag) => *flag,
            other @ (Self::Number(_) | Self::List(_)) => panic!("expected a flag, found {other:?}"),
        }
    }

    /// The list's entries, each a tuple of numbers.
    fn tuples(&self) -> &[Vec<u64>] {
        match self {
            Self::List(entries) => entries,
            other @ (Self::Number(_) | Self::Flag(_)) => panic!("expected a list, found {other:?}"),
        }
    }

    fn numbers(&self) -> Vec<u64> {
        self.tuples().iter().map(|tuple| tuple[0]).collect()
    }
}

fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .map(|run| run.parse().expect("number"))
        .collect()
}

/// Splits `text` at commas outside brackets and parentheses.
fn top_level(text: &str) -> Vec<&str> {
    let (mut depth, mut start, mut parts) = (0_i32, 0, Vec::new());
    for (at, c) in text.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts
}

fn field(text: &str) -> Field {
    match text {
        "true" => Field::Flag(true),
        "false" => Field::Flag(false),
        list if list.starts_with('[') => {
            let inner = &list[1..list.len() - 1];
            let entries = top_level(inner)
                .into_iter()
                .filter(|entry| !entry.is_empty());
            Field::List(entries.map(numbers).collect())
        }
        number => Field::Number(number.parse().expect("number field")),
    }
}

/// The entries `⟨…⟩` of the Lean list definition `name` in `model`.
fn vector(model: &str, name: &str) -> Vec<Vec<Field>> {
    let start = model
        .find(&format!("def {name}"))
        .unwrap_or_else(|| panic!("model defines {name}"));
    let body = &model[start..];
    let body = &body[..body.find("\n]").expect("vector end")];
    body.split('⟨')
        .skip(1)
        .map(|entry| {
            top_level(&entry[..entry.find('⟩').expect("entry end")])
                .into_iter()
                .map(field)
                .collect()
        })
        .collect()
}

#[test]
fn range_vector_replays_through_scans_of_the_shared_tree() {
    let cases = vector(MODEL, "rangeVector");
    assert_eq!(
        cases.len(),
        9,
        "the model's range cases were not all parsed"
    );
    for case in cases {
        let [absent, written, removed, lo, n, moved] = &case[..] else {
            panic!("a range case has six fields: {case:?}");
        };
        let (absent, written) = (absent.numbers(), written.numbers());
        let (lo, high) = (lo.number(), lo.number() + n.number() - 1);
        let mut graph = CellGraph::new();
        let mut table = Table::new(&mut graph);
        let source = table.source;
        let evaluations = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&evaluations);
        graph
            .add(over_cells(move |reads| {
                counter.fetch_add(1, Ordering::Relaxed);
                let mut sum = 0;
                reads.scan(source, &lo..=&high, |_, row| sum += row.value)?;
                Ok(sum)
            }))
            .expect("scan");
        for key in (0..20).filter(|key| !absent.contains(key)) {
            table.put(key, 1);
        }
        table.commit(&mut graph, 1).expect("commit");
        graph.settle_eager(&serial()).expect("settle");
        let before = table.rows.range_summary(&lo..=&high).expect("summary");
        // The model's commit writes over a removal of the same key.
        for key in removed
            .numbers()
            .into_iter()
            .filter(|key| !written.contains(key))
        {
            table.remove(key);
        }
        for &key in &written {
            table.put(key, 1);
        }
        table.commit(&mut graph, 2).expect("commit");
        let settled_once = evaluations.load(Ordering::Relaxed);
        graph.settle_eager(&serial()).expect("settle");
        let after = table.rows.range_summary(&lo..=&high).expect("summary");
        let rescanned = evaluations.load(Ordering::Relaxed) > settled_once;
        assert_eq!(
            after != before,
            moved.flag(),
            "summary verdict for {case:?}"
        );
        assert_eq!(rescanned, moved.flag(), "rescan verdict for {case:?}");
    }
}

type Page = Arc<Node<u64, Cell, CountAndMaxStamp, usize>>;

/// A paged store whose leaves holding any of the failing keys fail to load.
#[derive(Clone, Default)]
struct FailingKeys {
    pages: Arc<Mutex<Vec<Page>>>,
    failing: Arc<Mutex<Vec<u64>>>,
}

impl NodeStore<u64, Cell, CountAndMaxStamp> for FailingKeys {
    type Handle = usize;
    type Error = Injected;

    fn load(&self, handle: &usize) -> Result<Page, Injected> {
        let page = Arc::clone(&self.pages.lock().unwrap_or_else(PoisonError::into_inner)[*handle]);
        let failing = self.failing.lock().unwrap_or_else(PoisonError::into_inner);
        match page.body() {
            NodeBody::Leaf(entries) if entries.iter().any(|(key, _)| failing.contains(key)) => {
                Err(Injected)
            }
            NodeBody::Leaf(_) | NodeBody::Branch(_) => Ok(page),
        }
    }

    fn persist(&self, node: &Node<u64, Cell, CountAndMaxStamp, usize>) -> Result<usize, Injected> {
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        pages.push(Arc::new(node.clone()));
        Ok(pages.len() - 1)
    }
}

type FailingRows = PTree<u64, Cell, CountAndMaxStamp, FailingKeys>;

/// `rows` flushed and reopened cold, so every read loads its leaf.
fn cold(rows: &FailingRows) -> FailingRows {
    let flushed = rows.flush().expect("flush");
    let root = *flushed.root_handle().expect("rows");
    PTree::from_cold_root(rows.store().clone(), root, flushed.len(), flushed.summary())
}

fn commit_rows(
    graph: &mut Graph<u64, i64, Cell, FailingKeys>,
    rows: &mut FailingRows,
    source: worth_signal::SourceId,
    seq: u64,
    writes: &[(u64, i64)],
) {
    let edits = writes.iter().map(|&(key, value)| {
        Edit::Put(
            key,
            Cell {
                value,
                stamp: stamp(seq),
            },
        )
    });
    *rows = cold(&rows.edit_batch(edits.collect::<Vec<_>>()).expect("edit"));
    let changes = writes.iter().map(|&(key, _)| RowChange::Written { key });
    let mut batch = Batch::new();
    batch.rows(source, rows.clone(), changes);
    graph.commit(stamp(seq), batch).expect("commit");
}

#[test]
fn fault_vector_replays_as_fail_closed_settlements() {
    let readers: Vec<u64> = numbers(&MODEL[MODEL.find("def readers").expect("readers")..])
        .into_iter()
        .take(4)
        .collect();
    let cases = vector(MODEL, "faultVector");
    assert_eq!(
        cases.len(),
        6,
        "the model's fault cases were not all parsed"
    );
    for case in cases {
        let [writes, failing, accepted, outputs] = &case[..] else {
            panic!("a fault case has four fields: {case:?}");
        };
        let store = FailingKeys::default();
        let mut rows = PTree::new(store.clone());
        let mut graph = Graph::<u64, i64, Cell, FailingKeys>::new();
        let source = graph.add_source(rows.clone()).expect("source");
        let nodes: Vec<NodeId> = readers
            .iter()
            .map(|&key| {
                let reader = Signal::derive(
                    move |reads: &mut worth_signal::Reads<'_, u64, i64, Cell, FailingKeys>| {
                        Ok(2 * reads.row(source, &key)?.map_or(-100, |row| row.value) + 1)
                    },
                );
                graph.add(reader).expect("reader")
            })
            .collect();
        let all: Vec<(u64, i64)> = (0..500).map(|key| (key, 1)).collect();
        commit_rows(&mut graph, &mut rows, source, 1, &all);
        graph.settle_eager(&serial()).expect("settle");
        let writes: Vec<(u64, i64)> = writes
            .tuples()
            .iter()
            .map(|pair| (pair[0], pair[1] as i64))
            .collect();
        commit_rows(&mut graph, &mut rows, source, 2, &writes);
        *store.failing.lock().unwrap_or_else(PoisonError::into_inner) = failing.numbers();
        let settled = graph.settle_eager(&serial());
        store
            .failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        assert_eq!(settled.is_ok(), accepted.flag(), "{case:?}: {settled:?}");
        if let Err(error) = settled {
            assert_eq!(error, StoreFault::Storage(Injected));
        }
        let shown: Vec<u64> = nodes
            .iter()
            .map(|node| *graph.peek(*node).expect("peek").expect("output") as u64)
            .collect();
        assert_eq!(shown, outputs.numbers(), "{case:?}");
    }
}

#[test]
fn fork_vector_replays_as_isolated_branches() {
    const OFFSETS: u64 = 4;
    let cases = vector(MODEL, "forkVector");
    assert_eq!(cases.len(), 2, "the model's fork cases were not all parsed");
    for case in cases {
        let [writes, before, after] = &case[..] else {
            panic!("a fork case has three fields: {case:?}");
        };
        // Model page `p`, offset `o` is node `32 * p + o`: one graph page each.
        let mut base: Graph<u64, i64> = Graph::new();
        let inputs: Vec<NodeId> = (0..128)
            .map(|node| {
                base.add_input(i64::from(10 * (node / 32) + node % 32))
                    .expect("input")
            })
            .collect();
        base.settle_eager(&serial()).expect("settle");
        let mut fork = base.clone();
        for (seq, write) in writes.tuples().iter().enumerate() {
            let node = inputs[(32 * write[0] + write[1]) as usize];
            set_inputs(&mut fork, seq as u64 + 1, &[(node, write[2] as i64)]);
            fork.settle_eager(&serial()).expect("settle");
        }
        let read = |graph: &Graph<u64, i64>| -> Vec<u64> {
            (0..4)
                .flat_map(|page| (0..OFFSETS).map(move |offset| 32 * page + offset))
                .map(|node| {
                    *graph
                        .peek(inputs[node as usize])
                        .expect("peek")
                        .expect("value") as u64
                })
                .collect()
        };
        assert_eq!(read(&base), before.numbers(), "{case:?}");
        assert_eq!(read(&fork), after.numbers(), "{case:?}");
    }
}

#[test]
fn the_graph_reports_each_crossing_even_while_the_reading_is_dirty() {
    use worth_signal::{CausalBudget, ImpactSeed};
    let model =
        include_str!("../../../../proofs/lean/composition/relational_signal/ReadingMarks.lean");
    let path = model
        .lines()
        .find(|line| line.starts_with("def crossingVector "))
        .unwrap();
    let keys = numbers(path.split_once(":=").unwrap().1);
    let mut graph = CellGraph::new();
    let mut table = Table::new(&mut graph);
    let source = table.source;
    let node = graph
        .add(
            over_cells(move |reads| {
                let x = reads.row(source, &0)?.map_or(0, |row| row.value);
                let y = reads.row(source, &1)?.map_or(0, |row| row.value);
                Ok(x + y)
            })
            .lazy(),
        )
        .unwrap();
    table.put(0, 0);
    table.put(1, 1);
    table.commit(&mut graph, 1).unwrap();
    graph.get(node, &serial()).unwrap();
    assert_eq!(keys.len(), 3);
    for (revision, (key, value)) in (2..).zip(keys.into_iter().zip([3, 0, 9])) {
        let impact = graph
            .impact(
                &[ImpactSeed::Row(source, key)],
                CausalBudget {
                    max_depth: 1,
                    max_nodes: 1,
                },
            )
            .unwrap();
        assert!(impact.readers.iter().any(|(_, id)| *id == node));
        table.put(key, value);
        table.commit(&mut graph, revision).unwrap();
    }
}
