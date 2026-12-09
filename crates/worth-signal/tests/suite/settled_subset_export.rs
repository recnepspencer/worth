//! Exporting named nodes: exactly what the whole export holds for them,
//! once each, in node order, whatever order and repetition they are named
//! in. A node not up to date, removed, foreign, async, or reading a node
//! the whole export leaves out is left out too.

use worth_signal::{AspectMask, Graph, NodeId, SettledParts};

use crate::serial;
use crate::suite::plant::Plant;

/// The whole export of `plant` keeping only the nodes in `named`.
fn restricted(plant: &Plant, named: &[NodeId]) -> SettledParts<u64, i64> {
    let whole = plant.graph.export_settled();
    SettledParts {
        revision: whole.revision,
        nodes: whole
            .nodes
            .into_iter()
            .filter(|settled| named.contains(&settled.node))
            .collect(),
    }
}

fn exported(parts: &SettledParts<u64, i64>) -> Vec<NodeId> {
    parts.nodes.iter().map(|settled| settled.node).collect()
}

/// Every node of `plant`, live or removed, and an id from another graph
/// past its last slot.
fn every_id(plant: &Plant) -> Vec<NodeId> {
    let stranger = {
        let mut other: Graph<u64, i64> = Graph::new();
        (0..40)
            .map(|_| other.add_input(0).expect("input"))
            .last()
            .expect("fortieth")
    };
    vec![
        plant.rate,
        plant.flag,
        plant.cell,
        plant.band,
        plant.sum,
        plant.tail,
        plant.gated,
        plant.fetch,
        plant.served,
        stranger,
    ]
}

/// Each node alone, and every node named twice in reverse order, export
/// exactly what the whole export holds for them.
fn assert_restricts(plant: &Plant, stage: &str) {
    let ids = every_id(plant);
    for node in &ids {
        let named = plant.graph.export_settled_nodes([*node]);
        assert_eq!(named, restricted(plant, &[*node]), "{stage}: {node}");
    }
    let shuffled = ids.iter().rev().chain(ids.iter()).copied();
    let named = plant.graph.export_settled_nodes(shuffled);
    assert_eq!(named, plant.graph.export_settled(), "{stage}: every node");
}

#[test]
fn a_named_export_is_the_whole_export_restricted_to_the_named_nodes() {
    let mut plant = Plant::exporting();
    assert_restricts(&plant, "settled");
    let whole = exported(&plant.graph.export_settled());
    assert_eq!(
        whole,
        [
            plant.rate,
            plant.flag,
            plant.cell,
            plant.band,
            plant.sum,
            plant.tail,
            plant.gated
        ]
    );

    // A row `band` scans changes: `band`, `sum` and `tail` are dirty.
    plant
        .rows
        .put(15, 100, AspectMask::ALL)
        .commit(&mut plant.graph, 3)
        .expect("rows");
    assert_restricts(&plant, "dirty");
    let dirty = [plant.band, plant.sum, plant.tail];
    assert!(exported(&plant.graph.export_settled_nodes(dirty)).is_empty());

    // `gated` is removed and the eager nodes settle; lazy `tail` stays
    // dirty.
    plant.commit(4, |plant, batch| {
        batch.remove(plant.gated);
    });
    assert_restricts(&plant, "removed");
    let named = plant.graph.export_settled_nodes([
        plant.tail,
        plant.gated,
        plant.sum,
        plant.band,
        plant.sum,
    ]);
    assert_eq!(exported(&named), [plant.band, plant.sum]);
    assert_eq!(named.revision, plant.graph.revision());

    plant.graph.get(plant.tail, &serial()).expect("tail");
    assert_restricts(&plant, "tail read");
    let named = plant.graph.export_settled_nodes([plant.tail]);
    assert_eq!(exported(&named), [plant.tail]);
}
