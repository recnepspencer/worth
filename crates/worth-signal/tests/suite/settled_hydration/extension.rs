//! A partly hydrated graph takes in more of its export while a commit is
//! settling. What is already there keeps its record: a node the commit only
//! marked is still verified, not run, and a new node may read just what is
//! up to date and as its exporter saw it.

use worth_signal::{Error, NodeId, StoreFault};

use crate::suite::plant::Plant;
use crate::{serial, stamp};

/// The live plant and a reopening of it at 2 that holds `held` of it.
fn partly(held: impl Fn(&Plant) -> Vec<NodeId>) -> (Plant, Plant) {
    let live = Plant::exporting();
    let mut cold = Plant::reopened(&live, 2);
    let parts = live.graph.export_settled_nodes(held(&live));
    cold.graph.hydrate_settled_subset(parts).expect("hydrate");
    (live, cold)
}

fn extend(live: &Plant, cold: &mut Plant, nodes: &[NodeId]) -> Result<(), Error> {
    let mut parts = live.graph.export_settled_nodes(nodes.iter().copied());
    parts.revision = cold.graph.revision();
    cold.graph
        .extend_settled(parts)
        .map_err(|fault| match fault {
            StoreFault::Domain(error) => error,
            StoreFault::Storage(never) => match never {},
        })
}

/// Row 1 written at 3 as `value`, nothing settled yet.
fn write_cells_row(cold: &mut Plant, value: i64) {
    cold.rows
        .put(1, value)
        .commit(&mut cold.graph, 3)
        .expect("row");
}

#[test]
fn a_marked_node_is_still_verified_after_the_graph_is_extended() {
    let (mut live, mut cold) = partly(|p| vec![p.rate, p.cell, p.band, p.sum]);
    write_cells_row(&mut cold, 1);
    assert!(!cold.graph.is_current(cold.sum).expect("sum"));
    extend(&live, &mut cold, &[live.flag, live.gated]).expect("extend");
    cold.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(cold.runs(), 1, "`cell` read the row, and came out equal");
    cold.graph.get(cold.tail, &serial()).expect("tail");
    assert_eq!((cold.runs(), cold.values()), (1, live.values()));

    // Old and new nodes alike invalidate as the exporter's do.
    for plant in [&mut live, &mut cold] {
        plant.commit(4, |plant, batch| {
            batch.set(plant.rate, 7);
        });
        assert_eq!(plant.runs(), 3, "`cell`, `sum` and `gated`");
    }
    cold.graph.get(cold.tail, &serial()).expect("tail");
    live.graph.get(live.tail, &serial()).expect("tail");
    assert_eq!(cold.values(), live.values());
}

#[test]
fn a_new_node_reads_only_what_stands_as_its_exporter_saw_it() {
    for (value, joins) in [(1, true), (9, false)] {
        let (live, mut cold) = partly(|p| vec![p.rate, p.cell, p.band]);
        write_cells_row(&mut cold, value);
        let refused = Err(Error::InvalidSettled { node: cold.sum });
        let before = (cold.graph.marked(), cold.graph.export_settled());
        assert_eq!(extend(&live, &mut cold, &[live.sum]), refused, "marked");
        assert_eq!((cold.graph.marked(), cold.graph.export_settled()), before);

        cold.graph.get(cold.cell, &serial()).expect("cell");
        assert_eq!(cold.runs(), 1);
        let expected = if joins { Ok(()) } else { refused };
        assert_eq!(extend(&live, &mut cold, &[live.sum]), expected, "{value}");
        cold.graph.get(cold.sum, &serial()).expect("sum");
        assert_eq!(cold.runs(), u64::from(!joins), "{value}");
        assert_eq!(cold.graph.revision(), stamp(3));
    }
}
