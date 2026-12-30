//! A projected stamp moves only when the projection changes. The exact stamp moves on every change.

use crate::{over_cells, serial, stamp, Cell, CellGraph, Table};

use super::same_revision_changes::{produce, row_reader, source_of_fifty};

#[test]
fn explanation_reports_exact_and_observed_change_stamps_apart() {
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(5, 50);
    rows.commit(&mut graph, 1).unwrap();
    let level = graph
        .add(
            row_reader(source)
                .observed_by(|a, b| a / 10 == b / 10)
                .produces(source, 6, |v, stamp| {
                    Some(Cell {
                        value: v / 10,
                        stamp,
                    })
                }),
        )
        .unwrap();
    graph.settle_eager(&serial()).unwrap();
    rows.put(5, 53);
    rows.commit(&mut graph, 2).unwrap();
    graph.settle_eager(&serial()).unwrap();

    let explained = graph.explain(level).unwrap();
    assert_eq!(explained.changed_at, stamp(2));
    assert_eq!(explained.observed_changed_at, stamp(1));
    // A new reader must see the same version as one that stayed asleep.
    let late = graph
        .add(over_cells(move |r| {
            let row = r.row(source, &6)?.unwrap();
            assert_eq!(row.stamp, stamp(1));
            Ok(row.value)
        }))
        .unwrap();
    graph.settle_eager(&serial()).unwrap();
    assert_eq!(graph.peek(late).unwrap(), Some(&5));
}

#[test]
fn same_revision_refresh_obeys_the_recorded_projection() {
    use worth_signal::SettledRead;
    for next in [53, 60] {
        let (mut g, source) = source_of_fifty();
        let writer = g
            .add(
                row_reader(source)
                    .observed_by(|a, b| a / 10 == b / 10)
                    .produces(source, 6, |v, stamp| {
                        Some(Cell {
                            value: v / 10,
                            stamp,
                        })
                    }),
            )
            .unwrap();
        let exact = g.add(over_cells(move |r| Ok(*r.get(writer)?))).unwrap();
        let point = g
            .add(over_cells(move |r| Ok(r.row(source, &6)?.unwrap().value)))
            .unwrap();
        let scalar = g
            .add(over_cells(move |r| {
                Ok(r.producer_value(source, &6)?.unwrap() / 10)
            }))
            .unwrap();
        let scan = g
            .add(over_cells(move |r| {
                let mut total = 0;
                r.scan(source, &6..=&6, |_, c| total += c.value)?;
                Ok(total)
            }))
            .unwrap();
        g.settle_eager(&serial()).unwrap();
        let report = produce(&mut g, source, next);
        assert_eq!(g.peek(exact).unwrap(), Some(&next));
        for id in [point, scalar, scan] {
            let read = g.recorded_reads(id).unwrap().next();
            assert!(matches!(read, Some(SettledRead::Node {
                node, observed: true, ..
            }) if node == writer));
            assert_eq!(g.peek(id).unwrap(), Some(&(next / 10)));
            assert_eq!(report.changed().contains(&id), next == 60);
            assert!(!report.cut_off_nodes().contains(&id));
        }
    }
}
