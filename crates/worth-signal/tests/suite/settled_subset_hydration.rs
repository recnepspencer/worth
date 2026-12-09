//! Cold reopen a subset at a time: each hydration starts only the nodes it
//! names, leaves the rest not current, and may read only nodes an earlier
//! hydration admitted at the same revision. Reopened in pieces, the graph
//! then invalidates exactly as its exporter does; parts it refuses leave it
//! exactly as it was.

use std::collections::BTreeMap;

use worth_signal::{AspectMask, Batch, Error, NodeId, SettledParts, SettledRead, SettledShape};

use crate::suite::plant::Plant;
use crate::{serial, stamp, CellGraph};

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
            |plant, batch| plant.rows.put(1, 40, AspectMask::ALL).stage(batch, 4),
            2,
            true,
        ),
        (
            |plant, batch| plant.rows.put(12, 9, AspectMask::ALL).stage(batch, 5),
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
    assert_eq!(refused, Err(Error::InvalidSettled { node: cold.band }));
    let refused = cold.graph.hydrate_settled_subset(parts(&[live.tail]));
    assert_eq!(refused, Err(Error::InvalidSettled { node: cold.tail }));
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
    let refuse = |cold: &mut Plant, parts: SettledParts<u64, i64>, expected| {
        let before = standing(cold);
        assert_eq!(cold.graph.hydrate_settled_subset(parts), expected);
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
        .put(25, 0, AspectMask::ALL)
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

#[test]
fn a_bound_subset_reads_earlier_hydrations_through_the_binding() {
    let live = Plant::exporting();
    let mut graph = CellGraph::new();
    graph.commit(stamp(2), Batch::new()).expect("checkpoint");
    graph.add_input(0).expect("shifts every id");
    let mut cold = Plant::declare(graph, live.rows.rows.clone());
    let pairs = |plant: &Plant| [plant.rate, plant.flag, plant.cell, plant.band, plant.sum];
    let binding: BTreeMap<NodeId, NodeId> = pairs(&live).into_iter().zip(pairs(&cold)).collect();
    assert!(binding.iter().all(|(exported, bound)| exported != bound));

    let first = live.graph.export_settled_nodes([live.rate, live.cell]);
    cold.graph
        .hydrate_settled_subset_as(first, &binding)
        .expect("hydrate");
    let second = live.graph.export_settled_nodes([live.band, live.sum]);
    let mut unbound = binding.clone();
    unbound.remove(&live.cell);
    let refused = cold
        .graph
        .hydrate_settled_subset_as(second.clone(), &unbound);
    assert_eq!(refused, Err(Error::InvalidSettled { node: live.sum }));
    cold.graph
        .hydrate_settled_subset_as(second, &binding)
        .expect("hydrate");
    assert_eq!(
        cold.graph.marked(),
        [cold.tail, cold.gated, cold.fetch, cold.served]
    );
    assert_eq!(
        cold.graph.peek(cold.sum).expect("sum"),
        live.graph.peek(live.sum).expect("sum")
    );
}
