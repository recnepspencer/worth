//! Cold reopen a subset at a time: each hydration starts only the nodes it
//! names, leaves the rest not current, and may read only nodes an earlier
//! hydration admitted at the same revision. Reopened in pieces, the graph
//! then invalidates exactly as its exporter does; parts it refuses leave it
//! exactly as it was. A graph that has moved on takes in more of its own
//! history the same way, over the hydrated nodes that still stand.

use worth_ptree::{HeapNodeStore, PTree};
use worth_signal::{
    Batch, Error, EvaluationMode, NodeId, SettledNode, SettledParts, SettledRead, SettledShape,
    StoreFault,
};

use crate::suite::plant::Plant;
use crate::{over_cells, serial, stamp, CellGraph, Table};

/// What a refused hydration must leave as it found.
fn standing(plant: &Plant) -> impl PartialEq + std::fmt::Debug + use<> {
    let graph = &plant.graph;
    (
        graph.revision(),
        graph.marked(),
        plant.values(),
        graph.export_settled(),
    )
}

#[test]
fn hydrating_subsets_in_turn_starts_each_alone_and_then_invalidates_as_the_exporter() {
    let mut live = Plant::exporting();
    let mut cold = Plant::reopened(&live, 2);
    let pieces = [
        vec![live.rate, live.cell],
        vec![live.band, live.sum],
        vec![live.tail],
        vec![live.flag, live.gated],
    ];
    let mut unhydrated = vec![
        cold.cell,
        cold.band,
        cold.sum,
        cold.tail,
        cold.gated,
        cold.fetch,
        cold.served,
    ];
    assert_eq!(cold.graph.marked(), unhydrated);
    for piece in pieces {
        let parts = live.graph.export_settled_nodes(piece.iter().copied());
        assert_eq!(parts.nodes.len(), piece.len());
        cold.graph.hydrate_settled_subset(parts).expect("hydrate");
        unhydrated.retain(|node| !piece.contains(node));
        assert_eq!(cold.graph.marked(), unhydrated);
        assert!(cold.graph.has_marked());
    }
    assert_eq!(unhydrated, [cold.fetch, cold.served]);
    cold.graph.settle_eager(&serial()).expect("settle");
    assert_eq!((cold.runs(), cold.values()), (0, live.values()));
    assert!(!cold.graph.has_marked());

    // Every read restored, row, range, node and gate, invalidates as it
    // did: the eager nodes it reaches evaluate, and lazy `tail` waits.
    type Edit = fn(&mut Plant, &mut Batch<u64, i64, crate::Cell>);
    let steps: [(Edit, u64, bool); 4] = [
        (
            |plant, batch| {
                batch.set(plant.rate, 7);
            },
            3,
            true,
        ),
        (
            |plant, batch| plant.rows.put(1, 40).stage(batch, 4),
            2,
            true,
        ),
        (
            |plant, batch| plant.rows.put(12, 9).stage(batch, 5),
            2,
            true,
        ),
        (
            |plant, batch| {
                batch.set(plant.flag, 0);
            },
            0,
            false,
        ),
    ];
    for (at, (edit, runs, reaches_tail)) in steps.into_iter().enumerate() {
        let seq = at as u64 + 3;
        live.commit(seq, edit);
        cold.commit(seq, edit);
        assert_eq!((live.runs(), cold.runs()), (runs, runs), "commit {seq}");
        let waiting = if reaches_tail {
            vec![cold.tail]
        } else {
            vec![]
        };
        assert_eq!(cold.graph.marked(), waiting, "commit {seq}");
        live.graph.get(live.tail, &serial()).expect("tail");
        cold.graph.get(cold.tail, &serial()).expect("tail");
        assert_eq!(cold.values(), live.values(), "commit {seq}");
        let tail_runs = u64::from(reaches_tail);
        assert_eq!(
            (live.runs(), cold.runs()),
            (tail_runs, tail_runs),
            "tail after {seq}"
        );
    }
}

#[test]
fn nodes_left_out_settle_themselves_and_are_never_hydrated_over() {
    let mut live = Plant::exporting();
    let parts = |nodes: &[NodeId]| live.graph.export_settled_nodes(nodes.iter().copied());
    let mut cold = Plant::reopened(&live, 2);
    cold.graph
        .hydrate_settled_subset(parts(&[live.rate, live.cell]))
        .expect("hydrate");
    cold.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        cold.runs(),
        3,
        "band, sum and gated evaluate; cell does not"
    );
    assert_eq!(cold.graph.marked(), [cold.tail]);

    // `band` evaluated here, and `tail` reads `sum`, which did: neither
    // may start from the exporter's state.
    let before = standing(&cold);
    let refused = cold.graph.hydrate_settled_subset(parts(&[live.band]));
    assert_eq!(
        refused,
        Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
            node: cold.band
        }))
    );
    let refused = cold.graph.hydrate_settled_subset(parts(&[live.tail]));
    assert_eq!(
        refused,
        Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
            node: cold.tail
        }))
    );
    assert_eq!(standing(&cold), before);

    live.commit(3, |plant, batch| {
        batch.set(plant.rate, 1);
    });
    cold.commit(3, |plant, batch| {
        batch.set(plant.rate, 1);
    });
    cold.graph.get(cold.tail, &serial()).expect("tail");
    live.graph.get(live.tail, &serial()).expect("tail");
    assert_eq!(cold.values(), live.values());
}

#[test]
fn refused_subsets_change_nothing() {
    let live = Plant::exporting();
    let parts = |nodes: &[NodeId]| live.graph.export_settled_nodes(nodes.iter().copied());
    let invalid = |node: NodeId| Err(Error::InvalidSettled { node });
    let refuse = |cold: &mut Plant, parts: SettledParts<u64, i64>, expected: Result<(), Error>| {
        let before = standing(cold);
        assert_eq!(
            cold.graph.hydrate_settled_subset(parts),
            expected.map_err(worth_signal::StoreFault::Domain)
        );
        assert_eq!(standing(cold), before);
    };

    let mut stale = Plant::reopened(&live, 3);
    let presented = Err(Error::StaleStamp {
        current: stamp(3),
        presented: stamp(2),
    });
    refuse(&mut stale, parts(&[live.rate, live.cell]), presented);

    let mut cold = Plant::reopened(&live, 2);
    let mut reshaped = parts(&[live.rate, live.cell]);
    reshaped.nodes[1].shape = SettledShape::Input;
    refuse(&mut cold, reshaped, invalid(live.cell));
    // `rate` is declared afresh here, so `cell` cannot read it.
    refuse(&mut cold, parts(&[live.cell]), invalid(live.cell));
    // A bad last node refuses the whole subset: `rate` and `cell` too.
    let mut torn = parts(&[live.rate, live.cell, live.band, live.sum]);
    if let Some(SettledRead::Node { seen, .. }) = torn.nodes[3].reads.last_mut() {
        *seen = stamp(1);
    }
    refuse(&mut cold, torn, invalid(live.sum));
    assert_eq!(cold.graph.peek(cold.rate).expect("rate"), Some(&2));

    cold.graph
        .hydrate_settled_subset(parts(&[live.rate, live.cell]))
        .expect("hydrate");
    refuse(&mut cold, parts(&[live.cell]), invalid(live.cell));
    refuse(&mut cold, parts(&[live.rate]), invalid(live.rate));

    // A node admitted at revision 2 no longer stands once parts move the
    // graph on, though the commit at 3 touched nothing it read.
    let mut later = Plant::exporting();
    later
        .rows
        .put(25, 0)
        .commit(&mut later.graph, 3)
        .expect("rows");
    later.graph.settle_eager(&serial()).expect("settle");
    let moved_on = later.graph.export_settled_nodes([later.band, later.sum]);
    refuse(&mut cold, moved_on, invalid(live.sum));

    let mut removed = Plant::reopened(&live, 1);
    let mut batch = Batch::new();
    batch.remove(removed.gated);
    removed.graph.commit(stamp(2), batch).expect("remove");
    let unknown = Err(Error::UnknownNode { node: live.gated });
    refuse(
        &mut removed,
        parts(&[live.rate, live.flag, live.gated]),
        unknown,
    );
}

/// A plant that hydrated `sum` with all it reads and evaluated `gated`
/// itself; `tail`, which reads `sum`, has not started.
fn moved_on(live: &Plant) -> Plant {
    let mut cold = Plant::reopened(live, 2);
    let started = [live.rate, live.cell, live.band, live.sum];
    let started = live.graph.export_settled_nodes(started);
    cold.graph.hydrate_settled_subset(started).expect("hydrate");
    cold.graph.settle_eager(&serial()).expect("settle");
    assert_eq!((cold.runs(), cold.graph.marked()), (1, vec![cold.tail]));
    cold
}

#[test]
fn an_extension_starts_a_reader_of_a_hydrated_node_that_commits_left_standing() {
    let mut live = Plant::exporting();
    let mut cold = moved_on(&live);
    for plant in [&mut live, &mut cold] {
        plant.commit(3, |plant, batch| plant.rows.put(25, 0).stage(batch, 3));
    }
    let tail = live.graph.export_settled_nodes([live.tail]);
    assert!(cold.graph.hydrate_settled_subset(tail.clone()).is_err());
    cold.graph.extend_settled(tail).expect("extend");
    cold.graph.get(cold.tail, &serial()).expect("tail");
    assert_eq!((cold.runs(), cold.values()), (0, live.values()));

    live.runs();
    for plant in [&mut live, &mut cold] {
        plant.commit(4, |plant, batch| {
            batch.set(plant.rate, 7);
        });
        assert_eq!(plant.graph.marked(), [plant.tail]);
        plant.graph.get(plant.tail, &serial()).expect("tail");
        assert_eq!(plant.runs(), 4);
    }
    assert_eq!(cold.values(), live.values());
}

#[test]
fn an_extension_refuses_what_does_not_stand_here() {
    let live = Plant::exporting();
    let tail = live.graph.export_settled_nodes([live.tail]);
    let refuse = |cold: &mut Plant, parts: SettledParts<u64, i64>, error: Error| {
        let before = standing(cold);
        let refused = cold.graph.extend_settled(parts);
        assert_eq!(refused, Err(StoreFault::Domain(error)));
        assert_eq!(standing(cold), before);
    };
    let unread = Error::InvalidSettled { node: live.tail };

    // `sum` waits to be evaluated.
    let mut waiting = Plant::reopened(&live, 2);
    refuse(&mut waiting, tail.clone(), unread);
    // `sum` changed after `tail` read it.
    let mut changed = moved_on(&live);
    changed.commit(3, |plant, batch| {
        batch.set(plant.rate, 7);
    });
    let mut now = tail.clone();
    now.revision = stamp(3);
    refuse(&mut changed, now, unread);
    // Parts of another revision are no part of this graph's present.
    for at in [1, 3] {
        let mut parts = tail.clone();
        parts.revision = stamp(at);
        let error = Error::StaleStamp {
            current: stamp(2),
            presented: stamp(at),
        };
        refuse(&mut moved_on(&live), parts, error);
    }
    // A node evaluated here already has the reads it made.
    let mut cold = Plant::reopened(&live, 2);
    cold.graph.settle_eager(&serial()).expect("settle");
    let band = live.graph.export_settled_nodes([live.band]);
    refuse(&mut cold, band, Error::InvalidSettled { node: live.band });
}

#[test]
fn a_node_held_for_its_output_follows_its_reads_once_they_are_stated() {
    let live = Plant::exporting();
    let whole = live
        .graph
        .export_settled_nodes([live.rate, live.cell, live.band, live.sum]);
    let mut outputs = whole.clone();
    outputs.nodes[1].reads.clear();
    outputs.nodes[2].reads.clear();
    let mut cold = Plant::reopened(&live, 2);
    cold.graph.hydrate_settled_subset(outputs).expect("hydrate");
    let cell = SettledParts {
        revision: whole.revision,
        nodes: vec![whole.nodes[1].clone()],
    };
    cold.graph.extend_settled(cell).expect("state reads");
    assert!(cold.graph.is_current(cold.cell).expect("cell"));
    cold.graph.settle_eager(&serial()).expect("settle");
    cold.runs();

    // Row 1 is read by `cell`, stated; row 12 by `band`, still only held.
    let invalidated = cold.rows.put(12, 9).commit(&mut cold.graph, 3);
    assert_eq!(invalidated.expect("rows").entered(), []);
    let invalidated = cold.rows.put(1, 40).commit(&mut cold.graph, 4);
    let entered = invalidated.expect("rows").entered().to_vec();
    assert!(entered.contains(&cold.cell) && entered.contains(&cold.sum));
    cold.graph.settle_eager(&serial()).expect("settle");
    assert_eq!(cold.graph.peek(cold.cell).expect("cell"), Some(&45));
}

#[test]
fn reads_that_lead_a_held_node_back_to_itself_are_refused() {
    let mut graph = CellGraph::new();
    graph.commit(stamp(1), Batch::new()).expect("revision");
    let rows = Table::over(&mut graph, PTree::new(HeapNodeStore::new()));
    let source = rows.source;
    let held = graph
        .add(over_cells(move |reads| {
            Ok(reads.row(source, &1)?.map_or(0, |row| row.value))
        }))
        .expect("held");
    let settled = |node: NodeId, reads| SettledNode {
        node,
        shape: SettledShape::Derived {
            mode: EvaluationMode::Fresh,
        },
        value: Some(3),
        changed: stamp(1),
        changed_beyond_tolerance: stamp(1),
        anchor: None,
        reads,
    };
    let parts = |nodes| SettledParts {
        revision: stamp(1),
        nodes,
    };
    let start = graph.extend_settled(parts(vec![settled(held, vec![])]));
    start.expect("start");
    let near = graph
        .add(over_cells(move |reads| Ok(reads.get(held)? + 1)))
        .expect("near");
    let far = graph
        .add(over_cells(move |reads| Ok(reads.get(near)? + 1)))
        .expect("far");
    graph.settle_eager(&serial()).expect("settle");
    let reading = |node| SettledRead::Node {
        node,
        seen: stamp(1),
        tolerant: false,
    };
    let refused = graph.extend_settled(parts(vec![settled(held, vec![reading(far)])]));
    assert!(matches!(
        refused,
        Err(StoreFault::Domain(Error::InvalidSettled { .. }))
    ));
    let row = SettledRead::Row {
        source,
        key: 1,
        seen: None,
    };
    let stated = graph.extend_settled(parts(vec![settled(held, vec![row])]));
    stated.expect("an acyclic read");
    assert_eq!(graph.peek(far).expect("far"), Some(&5));
}
