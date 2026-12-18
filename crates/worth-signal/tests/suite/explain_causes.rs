//! Explanations come from recorded reads and their change stamps alone.

use worth_signal::{CausalBudget, Cause, Graph, ImpactSeed, Reading, Signal};

use crate::{over_cells, serial, set_inputs, stamp, CellGraph, Table};

#[test]
fn why_changed_follows_the_newest_read_down_to_the_input_written() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let quiet = graph.add_input(1).expect("quiet");
    let busy = graph.add_input(1).expect("busy");
    let sum = graph
        .add(Signal::derive(move |reads| {
            Ok(reads.get(quiet)? + reads.get(busy)?)
        }))
        .expect("sum");
    let top = graph
        .add(Signal::derive(move |reads| Ok(reads.get(sum)? * 2)))
        .expect("top");
    graph.settle_eager(&serial()).expect("settle");
    set_inputs(&mut graph, 1, &[(quiet, 2)]);
    set_inputs(&mut graph, 2, &[(busy, 5)]);
    graph.settle_eager(&serial()).expect("settle");

    let inspect = |max_depth, max_nodes| {
        graph
            .impact(
                &[ImpactSeed::Node(quiet), ImpactSeed::Node(busy)],
                CausalBudget {
                    max_depth,
                    max_nodes,
                },
            )
            .unwrap()
    };
    assert_eq!(inspect(2, 2).readers, [(1, sum), (2, top)]);
    assert!(!inspect(2, 2).truncated);
    assert!(inspect(1, 2).truncated);
    assert!(inspect(2, 1).truncated);
    assert!(inspect(0, 2).readers.is_empty());
    assert!(inspect(2, 0).truncated);
    assert!(!graph.has_marked());
    let chain = graph.why_changed(top).expect("why");
    let expected = [
        Cause::Node {
            node: top,
            at: stamp(2),
        },
        Cause::Node {
            node: sum,
            at: stamp(2),
        },
        Cause::Input {
            node: busy,
            at: stamp(2),
        },
    ];
    assert_eq!(chain, expected);
}

#[test]
fn why_changed_ends_at_the_row_or_range_that_moved() {
    let mut graph = CellGraph::new();
    let mut table = Table::new(&mut graph);
    let rows = table.source;
    let single = graph
        .add(over_cells(move |reads| {
            Ok(reads.row(rows, &3)?.map_or(0, |row| row.value))
        }))
        .expect("single");
    let total = graph
        .add(over_cells(move |reads| {
            let mut sum = 0;
            reads.scan(rows, &10..=&20, |_, row| sum += row.value)?;
            Ok(sum)
        }))
        .expect("total");
    table.put(3, 1).put(15, 4);
    table.commit(&mut graph, 1).expect("commit");
    graph.settle_eager(&serial()).expect("settle");

    assert_eq!(
        graph.why_changed(single).expect("why")[1],
        Cause::Row {
            source: rows,
            key: 3,
            at: stamp(1)
        }
    );
    let report = graph
        .impact(
            &[ImpactSeed::Row(rows, 15), ImpactSeed::Row(rows, 3)],
            CausalBudget {
                max_depth: 1,
                max_nodes: 2,
            },
        )
        .unwrap();
    assert_eq!(report.readers, [(1, single), (1, total)]);
    assert!(!report.truncated);
    let range = Cause::Range {
        source: rows,
        low: 10,
        high: 20,
        at: stamp(1),
    };
    assert_eq!(graph.why_changed(total).expect("why")[1], range);
    let readings = graph.explain(total).expect("explain").readings;
    let expected = Reading::Range {
        source: rows,
        low: 10,
        high: 20,
        part: None,
        rows_seen: 1,
        rows_now: 1,
        newest_now: Some(stamp(1)),
    };
    assert_eq!(readings, [expected]);
}

#[test]
fn larger_budgets_extend_the_same_prefix_for_permuted_seeds() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let inputs = [1, 2, 3].map(|n| graph.add_input(n).unwrap());
    let outputs = inputs.map(|input| {
        graph
            .add(Signal::derive(move |reads| reads.get(input).copied()))
            .unwrap()
    });
    graph.settle_eager(&serial()).unwrap();
    let mut seeds = inputs.map(ImpactSeed::Node);
    for _ in 0..3 {
        seeds.rotate_right(1);
        for max_nodes in 0..=3 {
            let impact = graph
                .impact(
                    &seeds,
                    CausalBudget {
                        max_nodes,
                        max_depth: 1,
                    },
                )
                .unwrap();
            assert_eq!(
                impact.readers,
                outputs
                    .iter()
                    .take(max_nodes)
                    .map(|n| (1, *n))
                    .collect::<Vec<_>>()
            );
            assert_eq!(impact.truncated, max_nodes < 3);
        }
    }
}

#[test]
fn simultaneous_reads_keep_their_own_stamps_when_one_changes_again() {
    for width in [32, 33] {
        let mut graph: Graph<u64, i64> = Graph::new();
        let inputs: Vec<_> = (0..width).map(|_| graph.add_input(0).unwrap()).collect();
        let first = inputs[0];
        let last = inputs[width - 1];
        let sum = graph
            .add(Signal::derive(move |reads| {
                let mut total = 0;
                for &input in &inputs {
                    total += reads.get(input)?;
                }
                Ok(total)
            }))
            .unwrap();
        graph.settle_eager(&serial()).unwrap();
        for (seq, writes) in [(1, vec![(first, 1), (last, 2)]), (2, vec![(first, 3)])] {
            set_inputs(&mut graph, seq, &writes);
            graph.settle_eager(&serial()).unwrap();
            let readings = graph.explain(sum).unwrap().readings;
            assert_eq!(readings.len(), width);
            for (at, reading) in readings.iter().enumerate() {
                let expected = if at == 0 {
                    stamp(seq)
                } else if at == width - 1 {
                    stamp(1)
                } else {
                    worth_id::Stamp::ZERO
                };
                assert!(
                    matches!(reading, Reading::Node { seen, .. } if *seen == expected),
                    "{reading:?}"
                );
            }
        }
    }
}
