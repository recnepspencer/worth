//! Graph reads disclose exactly what the reader may observe. A hidden row
//! is never entered: as a start, as a hop between visible rows or as an
//! end, it answers exactly as a row that never existed; an identified
//! edge whose own row is hidden answers as an absent edge; and every row
//! a walk or a neighbour read returns withholds what the reader may not
//! see, as `PinnedSnapshot::view` does.

use worth_query_decl::lowering::{Disclosed, EdgeDirection};
use worth_query_decl::EntityRef;
use worth_query_host::{Session, SnapshotRead};
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};
use worth_query_ops::{WalkLimit, WalkRelation};

use super::super::fixture::text;
use super::program::{edit, graph_home, nodes, Bridge, Graph, Link, Node, Tag, Tagged, HIDDEN};
use worth_query_decl::ScopeKey;

const SHARED: ScopeKey = ScopeKey::DEFAULT;

/// A graph the reader sees five nodes and one tag of, joined by links, a
/// visible identified bridge and a tag edge. When `crowded`, it also holds
/// rows and edges the reader may not see: a hidden hop from the first node
/// to the fourth, a hidden end out of the second, a hidden start into the
/// first, a hidden tag, and a bridge between visible nodes whose own row
/// is hidden. Answers the reader's session, the visible nodes, the hidden
/// nodes (when crowded) and the editor's session.
struct World {
    reader: Session<Graph>,
    editor: Session<Graph>,
    seen: Vec<EntityRef<Node>>,
    hidden: Vec<EntityRef<Node>>,
}

fn world(crowded: bool) -> World {
    let (home, editor, reader) = graph_home();
    let seen = edit(&editor, |w| {
        let v = nodes(w, SHARED, 5)?;
        let tag = w.in_scope(SHARED).insert(Tag { name: text("t") })?;
        w.relate::<Link>(v[0], v[1])?;
        w.relate::<Link>(v[1], v[2])?;
        w.relate::<Tagged>(v[0], tag)?;
        w.in_scope(SHARED)
            .relate_identified::<Bridge>(v[0], v[1], Bridge { span: 1 })?;
        Ok(v)
    });
    let hidden = match crowded {
        false => Vec::new(),
        true => edit(&editor, |w| {
            let h = nodes(w, HIDDEN, 3)?;
            let tag = w.in_scope(HIDDEN).insert(Tag { name: text("h") })?;
            for (from, to) in [
                (seen[0], h[0]),
                (h[0], seen[3]),
                (seen[1], h[1]),
                (h[2], seen[0]),
            ] {
                w.relate::<Link>(from, to)?;
            }
            w.relate::<Tagged>(seen[0], tag)?;
            w.in_scope(HIDDEN)
                .relate_identified::<Bridge>(seen[2], seen[4], Bridge { span: 2 })?;
            Ok(h)
        }),
    };
    drop(home);
    World {
        reader,
        editor,
        seen,
        hidden,
    }
}

/// Everything `session` observes through graph reads from each of
/// `starts` towards each of `ends`.
fn observed(session: &Session<Graph>, starts: &[EntityRef<Node>]) -> Vec<String> {
    let pin = session.pin().unwrap();
    let limits = [
        WalkLimit::UNBOUNDED,
        WalkLimit::new(0, usize::MAX),
        WalkLimit::new(1, usize::MAX),
        WalkLimit::new(usize::MAX, 2),
    ];
    let directions = [EdgeDirection::Out, EdgeDirection::In, EdgeDirection::Both];
    let mut seen = Vec::new();
    for &from in starts {
        for (direction, limit) in directions.iter().flat_map(|d| limits.map(|l| (*d, l))) {
            let link = pin.walk::<Link>(from, direction, limit).unwrap();
            let bridge = pin.walk::<Bridge>(from, direction, limit).unwrap();
            for walk in [link, bridge] {
                seen.push(format!(
                    "{from:?} {direction:?} {limit:?} {:?} {}",
                    walk.steps(),
                    walk.truncated()
                ));
            }
        }
        for rows in [0, 1, usize::MAX] {
            let out = pin.neighbors::<Link>(from, rows).unwrap();
            let into = pin.neighbors_in::<Link>(from, rows).unwrap();
            let bridged = pin.neighbors::<Bridge>(from, rows).unwrap();
            let tags = pin.neighbors::<Tagged>(from, rows).unwrap();
            seen.push(format!(
                "{from:?} {rows} {:?} {:?} {:?}",
                out.steps(),
                into.steps(),
                bridged.steps()
            ));
            seen.push(format!("{:?} {}", tags.steps(), tags.truncated()));
        }
        let walk = pin
            .walk::<Link>(from, EdgeDirection::Out, WalkLimit::new(8, 8))
            .unwrap();
        assert!(!walk.truncated());
        for &to in starts {
            let edges = (pin.edge::<Link>(from, to), pin.edge::<Bridge>(from, to));
            let reached = walk.rows().any(|row| row.entity() == to.id());
            seen.push(format!("{from:?} {to:?} {edges:?} {reached:?}"));
        }
    }
    seen
}

#[test]
fn hidden_rows_and_edges_read_exactly_as_absent_ones() {
    let crowded = world(true);
    let quiet = world(false);
    assert_eq!(
        crowded.seen, quiet.seen,
        "the visible rows have one id in both worlds"
    );
    // The hidden ids, held in one world and never in the other.
    let starts: Vec<_> = crowded
        .seen
        .iter()
        .chain(&crowded.hidden)
        .copied()
        .collect();
    assert_eq!(
        observed(&crowded.reader, &starts),
        observed(&quiet.reader, &starts)
    );
    // The editor sees what the reader may not, so the agreement is not vacuous.
    let pin = crowded.editor.pin().unwrap();
    let walk = pin
        .walk::<Link>(crowded.seen[0], EdgeDirection::Out, WalkLimit::new(8, 8))
        .unwrap();
    assert!(!walk.truncated());
    let reached = walk.rows().any(|row| row.entity() == crowded.seen[3].id());
    assert!(
        reached
            && pin
                .edge::<Bridge>(crowded.seen[2], crowded.seen[4])
                .unwrap()
    );
    assert_ne!(
        observed(&crowded.editor, &starts),
        observed(&quiet.editor, &starts)
    );
}

#[test]
fn hidden_nodes_and_identified_edges_never_spend_the_component_budget() {
    let crowded = world(true);
    let quiet = world(false);
    let relations = [WalkRelation::of::<Link>(), WalkRelation::of::<Bridge>()];
    let observe = |session: &Session<Graph>, root, edges| {
        let pin = session.pin().unwrap();
        let walk = pin.component(root, &relations, 10, edges).unwrap();
        (
            walk.steps()
                .iter()
                .map(|(d, row)| (*d, row.entity()))
                .collect::<Vec<_>>(),
            walk.truncated(),
        )
    };
    let root = crowded.seen[0];
    for edges in [0, 1, 3, 6, usize::MAX] {
        assert_eq!(
            observe(&crowded.reader, root, edges),
            observe(&quiet.reader, root, edges)
        );
    }
    assert_eq!(
        observe(&crowded.reader, crowded.hidden[0], 0),
        (vec![], false)
    );
    let expected = crowded.seen[..3]
        .iter()
        .enumerate()
        .map(|(d, row)| (d, row.id()))
        .collect();
    assert_eq!(observe(&crowded.reader, root, 6), (expected, false));
    assert_eq!(observe(&crowded.editor, root, usize::MAX).0.len(), 8);
}

#[test]
fn rows_reached_withhold_what_the_reader_may_not_observe() {
    let World {
        reader,
        editor,
        seen,
        ..
    } = world(true);
    for (session, weight_shown) in [(&reader, false), (&editor, true)] {
        let pin = session.pin().unwrap();
        let walk = pin
            .walk::<Link>(seen[0], EdgeDirection::Out, WalkLimit::UNBOUNDED)
            .unwrap();
        let neighbours = pin.neighbors::<Link>(seen[0], usize::MAX).unwrap();
        let links = [WalkRelation::of::<Link>(), WalkRelation::of::<Bridge>()];
        let component = pin.component(seen[0], &links, 10, 30).unwrap();
        for row in walk.rows().chain(neighbours.rows()).chain(component.rows()) {
            let (view, row_read) = (row.view().unwrap(), pin.view(row.id().unwrap()).unwrap());
            assert_eq!(view.label, row_read.label);
            assert_eq!(view.weight, row_read.weight);
            assert_eq!(matches!(view.weight, Disclosed::Present(_)), weight_shown);
        }
        assert!(walk.rows().count() >= 3);
    }
}
