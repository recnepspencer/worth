//! Produced keys: a derived node's output stands for a row of a source.
//! Reading that key reads the producer, waiting while it is dirty, so a
//! chain of producers of any depth settles in one eager pass, a cycle
//! through produced keys is refused, and the key's snapshot row is shadowed
//! for exactly as long as the producer lives.

use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::Stamp;
use worth_signal::{AspectMask, Batch, Error, NodeId, SourceId};

use crate::{over_cells, policies, serial, stamp, Cell, CellGraph, Table};

const LINKS: u64 = 200;

/// The row a producer makes of its output.
fn cell(value: &i64, stamp: Stamp) -> Option<Cell> {
    Some(Cell {
        value: *value,
        stamp,
    })
}

fn read(
    reads: &mut worth_signal::Reads<'_, u64, i64, Cell>,
    source: SourceId,
    key: u64,
) -> Result<i64, worth_signal::Pending> {
    Ok(reads
        .row(source, &key, AspectMask::ALL)?
        .map_or(0, |row| row.value))
}

/// A chain of `LINKS` producers over one source: link 0 produces key 0
/// from the input, and link `i` produces key `i` as key `i - 1` plus one.
/// Every link also reads the input, so a commit to it seeds the whole
/// chain at once and only the links' heights order it.
fn chain() -> (CellGraph, NodeId, Vec<NodeId>) {
    chain_added((0..LINKS).collect())
}

/// The same chain, its links added to the graph in `order` of keys and
/// returned by key.
fn chain_added(order: Vec<u64>) -> (CellGraph, NodeId, Vec<NodeId>) {
    let mut graph = CellGraph::new();
    let source = Table::new(&mut graph).source;
    let start = graph.add_input(1).expect("input");
    let mut links = vec![None; order.len()];
    for key in order {
        let link = if key == 0 {
            over_cells(move |reads| Ok(*reads.get(start)?))
        } else {
            over_cells(move |reads| {
                reads.get(start)?;
                Ok(read(reads, source, key - 1)? + 1)
            })
        };
        links[key as usize] = Some(graph.add(link.produces(source, key, cell)).expect("link"));
    }
    (
        graph,
        start,
        links
            .into_iter()
            .map(|link| link.expect("every key"))
            .collect(),
    )
}

fn budget(units: u64) -> Work {
    let budget = ExecutionBudget::new(Some(units), None);
    Work::new(
        ExecutionRequestPolicy::Serial,
        budget,
        CancellationSource::new().token(),
    )
}

#[test]
fn two_hundred_link_produced_chain_settles_in_one_eager_pass() {
    let (mut graph, start, links) = chain();
    let last = *links.last().expect("links");
    graph.settle_eager(&serial()).expect("first settle");
    assert_eq!(graph.peek(last).expect("peek"), Some(&200));

    let mut batch = Batch::new();
    batch.set(start, 11);
    graph.commit(stamp(1), batch).expect("commit");
    let report = graph.settle_eager(&serial()).expect("one pass");
    assert_eq!(report.evaluated(), LINKS);
    assert_eq!(report.changed().len(), links.len());
    assert_eq!(graph.peek(last).expect("peek"), Some(&210));
    assert!(!graph.has_marked());
}

#[test]
fn raised_heights_settle_the_chain_in_exactly_one_attempt_per_link() {
    let (mut graph, start, links) = chain();
    let mut cold = graph.clone();
    // Never settled, every link is at height 0 and is first found waiting.
    assert!(matches!(
        cold.settle_eager(&budget(LINKS)),
        Err(Error::Work(_))
    ));
    graph
        .settle_eager(&serial())
        .expect("first settle raises heights");
    let mut batch = Batch::new();
    batch.set(start, 5);
    graph.commit(stamp(1), batch).expect("commit");
    graph
        .settle_eager(&budget(LINKS))
        .expect("one attempt per link");
    assert_eq!(graph.peek(links[199]).expect("peek"), Some(&204));
}

#[test]
fn heights_found_by_nested_pulls_settle_a_reversed_chain_in_one_attempt_per_link() {
    // Added last link first, the chain settles through one nested pull, so
    // every height comes from a link leaving the pull stack.
    let (mut graph, start, links) = chain_added((0..LINKS).rev().collect());
    graph
        .settle_eager(&serial())
        .expect("first settle raises heights");
    let mut batch = Batch::new();
    batch.set(start, 5);
    graph.commit(stamp(1), batch).expect("commit");
    graph
        .settle_eager(&budget(LINKS))
        .expect("one attempt per link");
    assert_eq!(graph.peek(links[199]).expect("peek"), Some(&204));
}

#[test]
fn cycle_through_produced_keys_is_refused_alike_under_every_policy() {
    for policy in policies() {
        let mut graph = CellGraph::new();
        let source = Table::new(&mut graph).source;
        let a = over_cells(move |reads| Ok(read(reads, source, 2)? + 1)).produces(source, 1, cell);
        let a = graph.add(a).expect("a");
        let b = over_cells(move |reads| Ok(read(reads, source, 1)? + 1)).produces(source, 2, cell);
        let b = graph.add(b).expect("b");
        for _ in 0..2 {
            let settled = graph.settle_eager(&crate::work(policy));
            assert_eq!(
                settled.map(|_| ()),
                Err(Error::Cycle { node: a }),
                "{policy:?}"
            );
            assert_eq!(graph.marked(), [a, b]);
            assert_eq!(graph.peek(a).expect("peek"), None);
        }
    }
}

#[test]
fn producer_shadows_its_key_for_exactly_as_long_as_it_lives() {
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(5, 50, AspectMask::ALL);
    rows.commit(&mut graph, 1).expect("rows");
    let reader = graph
        .add(over_cells(move |reads| read(reads, source, 5)))
        .expect("reader");
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(reader).expect("peek"), Some(&50));

    let input = graph.add_input(7).expect("input");
    let producer = over_cells(move |reads| Ok(*reads.get(input)?)).produces(source, 5, cell);
    let producer = graph.add(producer).expect("producer");
    assert!(
        !graph.is_current(reader).expect("current"),
        "declaring dirties the reader"
    );
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(reader).expect("peek"), Some(&7));

    let twice = over_cells(move |_| Ok(0)).produces(source, 5, cell);
    assert_eq!(
        graph.add(twice).map(|_| ()),
        Err(Error::DuplicateObligation { node: producer })
    );
    let mut fork = graph.clone();

    let mut batch = Batch::new();
    batch.remove(producer);
    graph.commit(stamp(2), batch).expect("remove");
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(reader).expect("peek"), Some(&50));

    let mut batch = Batch::new();
    batch.set(input, 8);
    fork.commit(stamp(2), batch).expect("fork commit");
    fork.settle_eager(&serial()).expect("fork settle");
    assert_eq!(
        fork.peek(reader).expect("peek"),
        Some(&8),
        "the fork keeps its producer"
    );
}

#[test]
fn scan_yields_produced_rows_in_key_order_in_place_of_the_snapshot() {
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    for key in 0..10 {
        rows.put(key, 1, AspectMask::ALL);
    }
    rows.commit(&mut graph, 1).expect("rows");
    let input = graph.add_input(100).expect("input");
    for key in [3, 20] {
        let producer =
            over_cells(move |reads| Ok(*reads.get(input)? + i64::try_from(key).expect("key")));
        graph
            .add(producer.produces(source, key, cell))
            .expect("producer");
    }
    let scan = graph
        .add(over_cells(move |reads| {
            let mut seen = Vec::new();
            let count = reads.scan(source, &0..=&25, |key, row| seen.push((*key, row.value)))?;
            assert_eq!(count, u64::try_from(seen.len()).expect("count"));
            assert!(
                seen.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "{seen:?}"
            );
            Ok(seen.iter().map(|(_, value)| value).sum())
        }))
        .expect("scan");
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(graph.peek(scan).expect("peek"), Some(&(9 + 103 + 120)));

    let mut batch = Batch::new();
    batch.set(input, 200);
    graph.commit(stamp(2), batch).expect("commit");
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.evaluated(), 3, "two producers and the scan");
    assert_eq!(graph.peek(scan).expect("peek"), Some(&(9 + 203 + 220)));
}
