//! Graph walks over a parts graph: breadth-first in canonical
//! `(distance, EntityId)` order whatever order the edges were written in,
//! finite on cycles, never through a part the reader may not see, and,
//! inside a derived producer, tracked down to the empty adjacency of every
//! leaf, so the one edge that extends the walk re-evaluates it and an
//! unrelated edge does not.

use std::sync::Arc;

use cad_graph_court::READER;
use worth_id::EntityId;
use worth_relational::{EdgeDirection, ReadView, WalkLimit, MAIN};

use super::part_graph::{blank, part, root_of, Parts, ADMIN, HIDDEN, LINK, SEEN};

fn view(parts: &Parts, who: EntityId) -> ReadView {
    parts.home.view(MAIN, who, None).unwrap()
}

/// Commits `edges` between `nodes`, in the order given.
fn link(parts: &Parts, nodes: &[EntityId], edges: &[(usize, usize)]) {
    parts.act(|tx| {
        for (from, to) in edges {
            tx.relate(LINK, nodes[*from], nodes[*to])?;
        }
        Ok(())
    });
}

/// The canonical answer for parts found at each distance: by distance,
/// then by entity id, whatever order the ids were allocated in.
fn levels(levels: &[&[EntityId]]) -> Vec<(usize, EntityId)> {
    let mut walked: Vec<(usize, EntityId)> = (0..)
        .zip(levels)
        .flat_map(|(distance, level)| level.iter().map(move |part| (distance, *part)))
        .collect();
    walked.sort_unstable();
    walked
}

#[test]
fn a_walk_answers_in_distance_then_entity_order_whatever_the_edge_order() {
    let parts = Parts::new(blank());
    let nodes = parts.parts(6);
    link(
        &parts,
        &nodes,
        &[(0, 5), (5, 1), (0, 3), (3, 2), (0, 4), (4, 2)],
    );
    let walked = view(&parts, READER)
        .walk(
            (LINK, EdgeDirection::Out),
            &[nodes[0]],
            WalkLimit::UNBOUNDED,
        )
        .unwrap()
        .into_steps();
    let n = |at: usize| nodes[at];
    assert_eq!(
        walked,
        levels(&[&[n(0)], &[n(5), n(3), n(4)], &[n(2), n(1)]])
    );
}

#[test]
fn a_walk_around_a_cycle_visits_each_part_once_in_every_direction() {
    let parts = Parts::new(blank());
    let nodes = parts.parts(4);
    link(&parts, &nodes, &[(0, 1), (1, 2), (2, 0), (3, 2)]);
    let view = view(&parts, READER);
    let out = view
        .walk(
            (LINK, EdgeDirection::Out),
            &[nodes[0]],
            WalkLimit::UNBOUNDED,
        )
        .unwrap()
        .into_steps();
    let n = |at: usize| nodes[at];
    assert_eq!(out, levels(&[&[n(0)], &[n(1)], &[n(2)]]));
    let into = view
        .walk((LINK, EdgeDirection::In), &[nodes[0]], WalkLimit::UNBOUNDED)
        .unwrap()
        .into_steps();
    assert_eq!(into, levels(&[&[n(0)], &[n(2)], &[n(3), n(1)]]));
    let both = view
        .walk(
            (LINK, EdgeDirection::Both),
            &[nodes[0]],
            WalkLimit::UNBOUNDED,
        )
        .unwrap()
        .into_steps();
    assert_eq!(both, levels(&[&[n(0)], &[n(2), n(1)], &[n(3)]]));
}

#[test]
fn a_closure_measures_each_part_from_its_nearest_root_along_outgoing_edges() {
    let parts = Parts::new(blank());
    let nodes = parts.parts(5);
    link(&parts, &nodes, &[(0, 1), (1, 2), (2, 3), (4, 3)]);
    let view = view(&parts, READER);
    let closure = view
        .walk(
            (LINK, EdgeDirection::Out),
            &[nodes[0], nodes[4]],
            WalkLimit::UNBOUNDED,
        )
        .unwrap()
        .into_steps();
    let n = |at: usize| nodes[at];
    assert_eq!(closure, levels(&[&[n(4), n(0)], &[n(3), n(1)], &[n(2)]]));
    for (root, expected) in [
        (n(0), vec![n(0), n(1), n(2), n(3)]),
        (n(3), vec![n(3)]),
        (n(4), vec![n(4), n(3)]),
    ] {
        let walk = view
            .walk((LINK, EdgeDirection::Out), &[root], WalkLimit::new(5, 5))
            .unwrap();
        assert!(!walk.truncated());
        assert_eq!(
            walk.steps().iter().map(|&(_, id)| id).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn a_walk_never_passes_through_a_part_the_reader_may_not_see() {
    let parts = Parts::new(blank());
    let nodes = parts.act(|tx| Ok(vec![part(tx, SEEN)?, part(tx, HIDDEN)?, part(tx, SEEN)?]));
    link(&parts, &nodes, &[(0, 1), (1, 2)]);
    let full = view(&parts, ADMIN)
        .walk(
            (LINK, EdgeDirection::Out),
            &[nodes[0]],
            WalkLimit::UNBOUNDED,
        )
        .unwrap()
        .into_steps();
    assert_eq!(full.len(), 3);
    let reader = view(&parts, READER);
    assert_eq!(
        reader
            .walk(
                (LINK, EdgeDirection::Out),
                &[nodes[0]],
                WalkLimit::UNBOUNDED
            )
            .unwrap()
            .into_steps(),
        vec![(0, nodes[0])]
    );
    assert!(reader
        .walk(
            (LINK, EdgeDirection::Both),
            &[nodes[1]],
            WalkLimit::UNBOUNDED
        )
        .unwrap()
        .into_steps()
        .is_empty());
}

#[test]
fn a_derived_walk_reevaluates_for_an_edge_into_an_empty_adjacency_and_not_otherwise() {
    let parts = Parts::new(Arc::new(|reads, label| {
        let root = root_of(reads, label)?;
        Ok(reads.walk(LINK, EdgeDirection::Out, root)?.len() as i64)
    }));
    let nodes = parts.parts(6);
    link(&parts, &nodes, &[(0, 1), (1, 2)]);
    let label = parts.label(nodes[0]);
    assert_eq!(parts.shown(label), 3);
    let before = parts.calls();
    link(&parts, &nodes, &[(4, 5), (3, 0)]);
    assert_eq!(parts.calls(), before, "edges off the walk's out-adjacency");
    link(&parts, &nodes, &[(2, 3)]);
    assert_eq!(
        parts.calls(),
        before + 1,
        "the leaf's empty adjacency was read"
    );
    assert_eq!(parts.shown(label), 4);
}
