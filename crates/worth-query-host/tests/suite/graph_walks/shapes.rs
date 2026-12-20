//! A walk enters each row once in `(distance, EntityId)` order whatever the
//! graph's shape: around a cycle, through a self-loop and across a ladder
//! of diamonds whose paths double at every rung; and its depth and row
//! bounds cut it exactly where they say, telling when the row bound left
//! a row out.

use worth_query_decl::EntityRef;
use worth_query_host::{EntityId, Walk};
use worth_query_host::{PinnedSnapshot, WalkDirection, WalkLimit};

use super::program::{edit, graph_home, nodes, Bridge, Graph, Link, Node};
use worth_query_host::{ScopeKey, WalkRelation};

const SHARED: ScopeKey = ScopeKey::DEFAULT;

/// `ids` at `distance`, in `EntityId` order: one level of a walk.
fn level(distance: usize, ids: &[EntityId]) -> Vec<(usize, EntityId)> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.into_iter().map(|id| (distance, id)).collect()
}

/// What `walk` reached: each row's distance and id.
fn reached<E>(walk: &Walk<E>) -> Vec<(usize, EntityId)> {
    walk.steps()
        .iter()
        .map(|(at, row)| (*at, row.entity()))
        .collect()
}

fn out(
    pin: &PinnedSnapshot<Graph>,
    from: EntityRef<Node>,
    limit: WalkLimit,
) -> (Vec<(usize, EntityId)>, bool) {
    let walk = pin.walk::<Link>(from, WalkDirection::Out, limit).unwrap();
    (reached(&walk), walk.truncated())
}

#[test]
fn a_cycle_and_a_self_loop_enter_each_row_once() {
    let (_home, editor, _) = graph_home();
    let n = edit(&editor, |w| {
        let n = nodes(w, SHARED, 3)?;
        w.relate::<Link>(n[0], n[1])?;
        w.relate::<Link>(n[1], n[0])?;
        w.relate::<Link>(n[2], n[2])?;
        Ok(n)
    });
    let pin = editor.pin().unwrap();
    let all = WalkLimit::UNBOUNDED;
    assert_eq!(
        out(&pin, n[0], all),
        (vec![(0, n[0].id()), (1, n[1].id())], false)
    );
    let both = pin.walk::<Link>(n[1], WalkDirection::Both, all).unwrap();
    assert_eq!(reached(&both), [(0, n[1].id()), (1, n[0].id())]);
    // A self-loop: the walk stands still, the row is its own neighbour.
    assert_eq!(out(&pin, n[2], all), (vec![(0, n[2].id())], false));
    let looped = pin.neighbors::<Link>(n[2], usize::MAX).unwrap();
    assert_eq!(reached(&looped), [(1, n[2].id())]);
    assert!(pin.edge::<Link>(n[2], n[2]).unwrap());
    assert!(pin.reaches::<Link>(n[2], n[2]).unwrap());
    assert!(!pin.edge::<Link>(n[0], n[2]).unwrap());
}

/// A ladder of `rungs` diamonds: each rung's top row links to two middle
/// rows, which both link to the next rung's top.
fn ladder(rungs: usize) -> (Vec<EntityRef<Node>>, PinnedSnapshot<Graph>) {
    let (_home, editor, _) = graph_home();
    let n = edit(&editor, |w| {
        let n = nodes(w, SHARED, 3 * rungs + 1)?;
        for rung in 0..rungs {
            let (top, left, right, next) = (
                n[3 * rung],
                n[3 * rung + 1],
                n[3 * rung + 2],
                n[3 * rung + 3],
            );
            for (from, to) in [(top, left), (top, right), (left, next), (right, next)] {
                w.relate::<Link>(from, to)?;
            }
        }
        Ok(n)
    });
    (n, editor.pin().unwrap())
}

#[test]
fn a_diamond_is_entered_once_however_many_paths_reach_it() {
    let (n, pin) = ladder(1);
    let ids: Vec<EntityId> = n.iter().map(|node| node.id()).collect();
    let diamond = [
        level(0, &ids[..1]),
        level(1, &ids[1..3]),
        level(2, &ids[3..]),
    ]
    .concat();
    assert_eq!(out(&pin, n[0], WalkLimit::UNBOUNDED), (diamond, false));
    // Forty rungs hold 2^40 paths to the bottom; the walk enters each row once.
    let (n, pin) = ladder(40);
    let (walked, truncated) = out(&pin, n[0], WalkLimit::UNBOUNDED);
    assert_eq!((walked.len(), truncated), (n.len(), false));
    assert_eq!(walked.last(), Some(&(80, n[120].id())));
}

#[test]
fn the_depth_and_row_bounds_cut_the_walk_exactly_where_they_say() {
    let (n, pin) = ladder(1);
    let ids: Vec<EntityId> = n.iter().map(|node| node.id()).collect();
    let (top, middle) = (level(0, &ids[..1]), level(1, &ids[1..3]));
    let first_two = [top.clone(), middle.clone()].concat();
    let within = |depth, rows| out(&pin, n[0], WalkLimit::new(depth, rows));
    // Depth bounds what is asked for: nothing is left out.
    assert_eq!(within(0, usize::MAX), (top.clone(), false));
    assert_eq!(within(1, usize::MAX), (first_two.clone(), false));
    // Exactly as many rows as there are fits; one fewer leaves one out,
    // always the last in order.
    assert_eq!(within(1, 3), (first_two.clone(), false));
    assert_eq!(within(1, 2), (first_two[..2].to_vec(), true));
    assert!(!within(usize::MAX, 4).1);
    assert_eq!(within(usize::MAX, 3), (first_two, true));
    assert_eq!(within(usize::MAX, 0), (vec![], true));
    // Neighbours obey their row bound alike, and never list the start.
    let neighbours = |rows| {
        let walk = pin.neighbors::<Link>(n[0], rows).unwrap();
        (reached(&walk), walk.truncated())
    };
    assert_eq!(neighbours(2), (middle.clone(), false));
    assert_eq!(neighbours(1), (middle[..1].to_vec(), true));
    let into = pin.neighbors_in::<Link>(n[3], usize::MAX).unwrap();
    assert_eq!(reached(&into), middle);
}

#[test]
fn two_hops_of_a_diamond_project_the_shared_target_once() {
    use super::batch::Label;
    let (n, pin) = ladder(1);
    let first = pin.neighbors_many::<Link, Label>(&[n[0]], 2).unwrap();
    let second = pin
        .neighbors_many::<Link, Label>(first.unique_targets(), 2)
        .unwrap();
    assert_eq!(first.unique_targets().len(), 2);
    assert_eq!(second.for_source(n[1]), &[n[3]]);
    assert_eq!(second.for_source(n[2]), &[n[3]]);
    assert_eq!(second.unique_targets(), &[n[3]]);
    assert_eq!(pin.rows_projected(), 3);
    assert!(!second.truncated());
}

#[test]
fn a_component_crosses_alternating_edges_in_both_directions_once() {
    let (_home, editor, _) = graph_home();
    let n = edit(&editor, |w| {
        let n = nodes(w, SHARED, 6)?;
        w.relate::<Link>(n[0], n[1])?;
        w.in_scope(SHARED)
            .relate_identified::<Bridge>(n[2], n[1], Bridge { span: 1 })?;
        w.relate::<Link>(n[2], n[3])?;
        w.in_scope(SHARED)
            .relate_identified::<Bridge>(n[3], n[2], Bridge { span: 2 })?;
        w.relate::<Link>(n[4], n[5])?;
        Ok(n)
    });
    let pin = editor.pin().unwrap();
    let mut relations = [
        WalkRelation::of::<Bridge>(),
        WalkRelation::of::<Link>(),
        WalkRelation::of::<Link>(),
    ];
    let component = |rows, edges| {
        let walk = pin.component(n[0], &relations, rows, edges).unwrap();
        (reached(&walk), walk.truncated())
    };
    let whole = vec![
        (0, n[0].id()),
        (1, n[1].id()),
        (2, n[2].id()),
        (3, n[3].id()),
    ];
    assert_eq!(component(4, 8), (whole.clone(), false));
    assert_eq!(component(4, 7), (whole.clone(), true));
    assert_eq!(component(3, 8), (whole[..3].to_vec(), true));
    assert_eq!(component(4, 1), (whole[..2].to_vec(), true));
    assert_eq!(component(4, 0), (whole[..1].to_vec(), true));
    assert_eq!(component(0, 8), (vec![], true));
    let partial = pin.component(n[1], &relations, 4, 1).unwrap();
    relations.reverse();
    let reordered = pin.component(n[1], &relations, 4, 1).unwrap();
    assert_eq!(reached(&partial), reached(&reordered));
    let middle = pin.component(n[1], &relations, 4, 8).unwrap();
    let expected = [
        level(0, &[n[1].id()]),
        level(1, &[n[0].id(), n[2].id()]),
        level(2, &[n[3].id()]),
    ]
    .concat();
    assert_eq!(reached(&middle), expected);
    let split = pin.component(n[5], &relations, 2, 2).unwrap();
    assert_eq!(reached(&split), [(0, n[5].id()), (1, n[4].id())]);
    assert!(!split.truncated());
}

#[test]
fn a_component_checks_both_resolved_endpoint_tables_before_walking() {
    use super::super::fixture::text;
    use super::program::{Tag, Tagged};
    use worth_query_decl::{Declares, Relation, WorthSchema};
    use worth_query_host::Error;

    // Both aliases claim the name of the declared Node -> Tag relation.
    #[derive(WorthSchema)]
    #[worth(relation = "graph.tagged", from = Node, to = Node)]
    struct NodeLink;
    impl Declares<Relation, NodeLink> for Graph {}
    #[derive(WorthSchema)]
    #[worth(relation = "graph.tagged", from = Tag, to = Tag)]
    struct TagLink;
    impl Declares<Relation, TagLink> for Graph {}

    let (_home, editor, _) = graph_home();
    let (node, tag) = edit(&editor, |w| {
        let node = nodes(w, SHARED, 1)?[0];
        let tag = w.insert(Tag { name: text("t") })?;
        w.relate::<Tagged>(node, tag)?;
        Ok((node, tag))
    });
    let pin = editor.pin().unwrap();
    let outgoing = pin.component(node, &[WalkRelation::of::<NodeLink>()], 2, 2);
    let incoming = pin.component(tag, &[WalkRelation::of::<TagLink>()], 2, 2);
    for error in [outgoing.err(), incoming.err()] {
        assert!(matches!(error, Some(Error::Relational(reason))
            if matches!(*reason, worth_relational::Error::WrongTable { .. })));
    }
    assert_eq!(pin.rows_projected(), 0);
}
