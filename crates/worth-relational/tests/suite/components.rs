use std::collections::{BTreeMap, BTreeSet, VecDeque};

use worth_id::{EntityId, TableId};
use worth_relational::{Error, RelationEdge};

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;
#[path = "../../src/components.rs"]
mod engine;
#[path = "../../src/kernel/components.rs"]
mod kernel;

use engine::{
    ComponentEdge,
    ComponentEdit::{self, Link, Mobile, Prescribed, Relation, Remove},
    ComponentLink, Components,
};

use super::stored_value_conformance::lean_vector;

impl Components {
    // The differential tests keep the entire graph resident.
    fn apply(&mut self, edits: impl IntoIterator<Item = ComponentEdit>) -> engine::ComponentRepair {
        self.repair(edits, |_, _| Ok(())).unwrap()
    }
}

#[test]
fn a_sparse_opening_reads_only_losing_postings_or_visited_incidence() {
    // Two intact groups. Only the touched endpoints and their labels
    // are resident until the winner is known.
    let mut graph = Components::default();
    graph.restore(id(2), id(1));
    graph.restore(id(4), id(3));
    let joined = graph
        .repair([direct(2, 4, true)], |g, range| {
            let engine::Load::Members(label) = range else {
                panic!("join walked adjacency")
            };
            assert_eq!(label, id(3));
            g.restore(id(5), label);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        joined.changes.keys().copied().collect::<Vec<_>>(),
        [id(3), id(4), id(5)]
    );
    graph.restore_edges([direct(3, 4, true)]);
    let split = graph
        .repair([direct(2, 4, false)], |g, range| {
            let engine::Load::Incident(member) = range else {
                panic!("cut read a whole group")
            };
            if member == id(2) {
                g.restore_edges([direct(1, 2, true)]);
            }
            if member == id(3) {
                g.restore_edges([direct(3, 5, true)]);
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(split.splits, 1);
    assert_eq!(
        graph.members(id(3)).collect::<Vec<_>>(),
        [id(3), id(4), id(5)]
    );
}

fn id(n: u64) -> EntityId {
    EntityId::new(TableId::new(1), n, 0)
}

fn row(n: u64) -> EntityId {
    EntityId::new(TableId::new(2), n, 0)
}

fn direct(a: u64, b: u64, present: bool) -> ComponentEdit {
    Relation(RelationEdge::new(1, id(a), id(b)), present)
}

fn link(n: u64, a: u64, b: u64, participates: bool) -> ComponentEdit {
    Link(
        row(n),
        Some(ComponentLink {
            from: (a != 0).then(|| id(a)),
            to: (b != 0).then(|| id(b)),
            participates,
        }),
    )
}

fn ring() -> Components {
    let mut graph = Components::default();
    graph.apply((1..=6).flat_map(|i| [Mobile(id(i)), direct(i, i % 6 + 1, true)]));
    graph
}

#[test]
fn opposite_branch_cuts_split_only_the_merged_ring() {
    let left = direct(2, 3, false);
    let right = direct(5, 6, false);
    for (a, b) in [(left, right), (right, left)] {
        let mut branch = ring();
        let redundant = branch.apply([a]);
        assert_eq!(redundant.splits, 0);
        assert!(redundant.changes.is_empty());
        assert_eq!(branch.members(id(1)).count(), 6);
        let split = branch.apply([b]);
        assert_eq!((split.splits, split.joins), (1, 0));
        assert_eq!(branch.members(id(1)).collect::<Vec<_>>(), [1, 2, 6].map(id));
        assert_eq!(branch.members(id(3)).collect::<Vec<_>>(), [3, 4, 5].map(id));
        let mut merged = ring();
        assert_eq!(merged.apply([a, b]).changes, split.changes);
        assert_eq!(merged.members(id(3)).collect::<Vec<_>>(), [3, 4, 5].map(id));
    }
}

#[test]
fn split_and_rejoin_publish_only_final_membership() {
    let mut graph = ring();
    graph.apply([direct(6, 1, false)]);
    let cut = direct(3, 4, false);
    let join = direct(6, 2, true);
    let split = graph.apply([cut]);
    assert_eq!(split.splits, 1);
    assert_eq!(graph.label(id(6)), Some(id(4)));
    let rejoin = graph.apply([join]);
    assert_eq!(rejoin.joins, 1);
    assert_eq!(rejoin.visits, (4..=6).map(|i| (id(i), 1)).collect());
    assert_eq!(graph.members(id(1)).count(), 6);
    for edits in [[join, cut], [cut, join]] {
        let mut same = ring();
        same.apply([direct(6, 1, false)]);
        let result = same.apply(edits);
        assert_eq!((result.joins, result.splits), (0, 0));
        assert!(result.changes.is_empty());
        assert_eq!(same.members(id(1)).count(), 6);
    }
}

#[test]
fn deleting_the_least_relabels_every_survivor_and_retracts_incidence() {
    let mut graph = ring();
    let delta = graph.apply([Remove(id(1))]);
    assert_eq!(delta.splits, 0);
    assert_eq!(delta.changes.len(), 6);
    assert_eq!(graph.label(id(1)), None);
    assert_eq!(graph.members(id(1)).count(), 0);
    assert_eq!(
        graph.members(id(2)).collect::<Vec<_>>(),
        [2, 3, 4, 5, 6].map(id)
    );
    graph.apply([Mobile(id(1))]);
    assert_eq!(graph.incidences(id(1)).count(), 0);
    assert_eq!(graph.members(id(1)).collect::<Vec<_>>(), [id(1)]);
}

#[test]
fn an_absent_weak_end_keeps_incidence_without_conducting() {
    let mut graph = Components::default();
    let (x, y) = (id(1), id(2));
    let (posting, live) = kernel::link_endpoint(Some(x), false);
    assert_eq!(live, None);
    assert_eq!(kernel::link_endpoint(None::<EntityId>, false), (None, None));
    let mount = Link(
        row(1),
        Some(ComponentLink {
            from: posting,
            to: Some(y),
            participates: true,
        }),
    );
    graph.apply([Mobile(x), Mobile(y), link(1, 1, 2, true)]);
    graph.apply([Remove(x), mount]);
    assert_eq!(graph.incidences(x).count(), 1);
    assert_eq!(graph.label(x), None);
    assert_eq!(graph.label(y), Some(y));
    graph.apply([Mobile(x)]);
    assert_eq!(graph.label(y), Some(x));
}

#[test]
fn parallel_rows_keep_orientation_through_suppression_and_retargeting() {
    let mut graph = Components::default();
    graph.apply([
        Mobile(id(1)),
        Mobile(id(2)),
        Mobile(id(3)),
        link(1, 2, 1, true),
        link(2, 1, 2, true),
        direct(2, 1, true),
    ]);
    assert_eq!(graph.incidences(id(2)).count(), 3);
    assert!(graph
        .apply([direct(2, 1, false), Link(row(2), None)])
        .changes
        .is_empty());
    let reversed = graph.apply([link(1, 1, 2, true)]);
    assert!(reversed.visits.is_empty());
    assert_eq!(
        graph.incidences(id(2)).next(),
        Some((
            ComponentEdge::Row(row(1)),
            ComponentLink {
                from: Some(id(1)),
                to: Some(id(2)),
                participates: true
            }
        ))
    );
    assert_eq!(graph.apply([link(1, 1, 2, false)]).splits, 1);
    assert_eq!(graph.label(id(2)), Some(id(2)));
    let moved = graph.apply([link(1, 3, 2, true)]);
    assert_eq!(moved.joins, 1);
    assert_eq!(graph.label(id(3)), Some(id(2)));
    assert_eq!(graph.incidences(id(1)).count(), 0);
    assert_eq!(graph.incidences(id(3)).count(), 1);
}

#[test]
fn world_and_prescribed_supports_do_not_couple_mobile_covers() {
    let mut graph = Components::default();
    graph.apply([
        Prescribed(id(1)),
        Mobile(id(2)),
        Mobile(id(3)),
        link(1, 0, 2, true),
        link(2, 3, 0, true),
        link(3, 2, 1, true),
        direct(1, 3, true),
    ]);
    assert_eq!(graph.label(id(1)), None);
    assert_eq!(graph.label(id(2)), Some(id(2)));
    assert_eq!(graph.label(id(3)), Some(id(3)));
    assert_eq!(graph.incidences(id(1)).count(), 2);
    assert_eq!(graph.incidences(id(3)).last().unwrap().1.to, None);
    assert_eq!(graph.apply([Mobile(id(1))]).joins, 1);
    assert_eq!(graph.members(id(1)).collect::<Vec<_>>(), [1, 2, 3].map(id));
    assert_eq!(graph.apply([Prescribed(id(1))]).splits, 1);
    assert_eq!(graph.label(id(2)), Some(id(2)));
    assert_eq!(graph.label(id(3)), Some(id(3)));
}

#[test]
fn a_local_cut_visits_one_of_a_hundred_zones_and_a_join_only_the_losing_side() {
    let mut graph = Components::default();
    graph.apply(
        (1..=5000).map(|i| Mobile(id(i))).chain(
            (1..5000)
                .filter(|i| i % 50 != 0)
                .map(|i| direct(i, i + 1, true)),
        ),
    );
    let cut = graph.apply([direct(2525, 2526, false)]);
    assert_eq!(cut.visits, (2501..=2550).map(|i| (id(i), 1)).collect());
    assert_eq!(cut.splits, 1);
    let join = graph.apply([direct(2525, 2526, true)]);
    assert_eq!(join.visits, (2526..=2550).map(|i| (id(i), 1)).collect());
    assert_eq!(join.joins, 1);
    let redundant = graph.apply([direct(2510, 2540, true)]);
    assert!(redundant.visits.is_empty());
    assert!(redundant.changes.is_empty());
    for zone in 0..100 {
        assert_eq!(graph.members(id(50 * zone + 1)).count(), 50);
    }
}

#[test]
fn multigroup_join_uses_the_least_full_handle_in_either_order() {
    let a = EntityId::new(TableId::new(1), 4, 7);
    let b = EntityId::new(TableId::new(1), 4, 9);
    let c = id(5);
    let d = id(6);
    let edges = [
        Relation(RelationEdge::new(7, c, b), true),
        Relation(RelationEdge::new(8, d, c), true),
        Relation(RelationEdge::new(7, a, d), true),
    ];
    for order in [edges, [edges[2], edges[1], edges[0]]] {
        let mut graph = Components::default();
        graph.apply([Mobile(d), Mobile(c), Mobile(b), Mobile(a)]);
        let delta = graph.apply(order);
        assert_eq!(delta.joins, 3);
        assert_eq!(graph.members(a).collect::<Vec<_>>(), [a, b, c, d]);
        assert_eq!(graph.apply([Remove(a)]).splits, 0);
        assert_eq!(graph.members(b).collect::<Vec<_>>(), [b, c, d]);
    }
}

#[test]
fn component_vector_matches_the_lean_repair_trace() {
    let model = include_str!("../../../../proofs/lean/relational/Components.lean");
    let mut graph = Components::default();
    let mut actual = Vec::new();
    let batches = [
        vec![
            Prescribed(id(1)),
            Mobile(id(5)),
            Mobile(id(4)),
            Mobile(id(3)),
            Mobile(id(2)),
            link(1, 3, 4, false),
            link(2, 1, 2, true),
            link(3, 1, 4, true),
            link(4, 0, 3, true),
            direct(2, 3, true),
            direct(4, 5, true),
        ],
        vec![link(1, 3, 4, true)],
        vec![link(1, 5, 0, true)],
        vec![Remove(id(2))],
    ];
    for edits in batches {
        graph.apply(edits);
        actual.extend((0..=5).map(|i| graph.label(id(i)).map_or(0, EntityId::slot)));
    }
    assert_eq!(actual, lean_vector(model, "component_vector"));
}

// The oracle keeps authored tuples only. It scans every edge for each
// popped vertex, with no reverse index, incremental labels or repair seeds.
#[derive(Default)]
struct Cold {
    mobile: BTreeSet<u64>,
    relations: BTreeSet<(u64, u64)>,
    rows: BTreeMap<u64, (u64, u64, bool)>,
}

impl Cold {
    fn labels(&self) -> BTreeMap<EntityId, EntityId> {
        let mut unvisited = self.mobile.clone();
        let mut labels = BTreeMap::new();
        while let Some(root) = unvisited.pop_first() {
            let mut queue = VecDeque::from([root]);
            while let Some(u) = queue.pop_front() {
                labels.insert(id(u), id(root));
                let active = self
                    .rows
                    .values()
                    .filter_map(|&(a, b, on)| on.then_some((a, b)));
                for (a, b) in self.relations.iter().copied().chain(active) {
                    for (v, w) in [(a, b), (b, a)] {
                        if v == u && unvisited.remove(&w) {
                            queue.push_back(w);
                        }
                    }
                }
            }
        }
        labels
    }
}

#[test]
fn seeded_commits_match_fresh_breadth_first_search_after_every_step() {
    let mut seed = 0x1c56_29e0_d7f2_2253_u64;
    let mut draw = |n| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut graph = Components::default();
    let mut cold = Cold::default();
    let mut before = BTreeMap::new();
    for step in 0..1000 {
        let mut edits = Vec::new();
        let a = draw(24) + 1;
        match draw(10) {
            0..=2 => {
                cold.mobile.insert(a);
                edits.push(Mobile(id(a)));
            }
            3 => {
                cold.mobile.remove(&a);
                edits.push(Prescribed(id(a)));
            }
            4 => {
                cold.mobile.remove(&a);
                cold.rows.retain(|_, (u, v, _)| *u != a && *v != a);
                cold.relations.retain(|&(u, v)| u != a && v != a);
                edits.push(Remove(id(a)));
            }
            _ => {}
        }
        let removed = matches!(edits.first(), Some(Remove(_)));
        let endpoint = |v| if removed && v == a { a % 24 + 1 } else { v };
        for _ in 0..=draw(3) {
            let (r, u, v) = (draw(32), endpoint(draw(24) + 1), endpoint(draw(24) + 1));
            match draw(6) {
                0 => {
                    cold.relations.insert((u, v));
                    edits.push(direct(u, v, true));
                }
                1 => {
                    if let Some(&(x, y)) = cold
                        .relations
                        .iter()
                        .nth(draw(cold.relations.len().max(1) as u64) as usize)
                    {
                        cold.relations.remove(&(x, y));
                        edits.push(direct(x, y, false));
                    }
                }
                2 => {
                    cold.rows.remove(&r);
                    edits.push(Link(row(r), None));
                }
                _ => {
                    let b = endpoint(draw(25));
                    let on = draw(4) != 0;
                    cold.rows.insert(r, (u, b, on));
                    edits.push(link(r, u, b, on));
                }
            }
        }
        let delta = graph.apply(edits);
        let expected = cold.labels();
        let mut changes = BTreeMap::new();
        let mut overlaps = BTreeSet::new();
        for member in (1..=24).map(id) {
            let (old, new) = (before.get(&member).copied(), expected.get(&member).copied());
            assert_eq!(graph.label(member), new, "step {step}, member {member}");
            if old != new {
                changes.insert(member, (old, new));
            }
            if let (Some(a), Some(b)) = (old, new) {
                overlaps.insert((a, b));
            }
            let group: Vec<_> = expected
                .iter()
                .filter_map(|(&i, &l)| (l == member).then_some(i))
                .collect();
            assert_eq!(
                graph.members(member).collect::<Vec<_>>(),
                group,
                "step {step}"
            );
        }
        let old_groups = overlaps.iter().map(|p| p.0).collect::<BTreeSet<_>>().len();
        let new_groups = overlaps.iter().map(|p| p.1).collect::<BTreeSet<_>>().len();
        assert_eq!(delta.splits, overlaps.len() - old_groups, "step {step}");
        assert_eq!(delta.joins, overlaps.len() - new_groups, "step {step}");
        assert_eq!(delta.changes, changes, "step {step}");
        before = expected;
    }
}
