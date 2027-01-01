//! One projection per distinct visible target, with per-source attribution.
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::{BoundedString, ScopeKey};

use worth_query_ops::OpsReadExt;
use worth_query_ops::ReadHeadOpsExt;

use super::super::fixture::text;
use super::program::{
    act, graph_home, AddStarLeaves, Around, Degree, DeleteTag, Graph, InsertNodes, Label, Link,
    LinkNewHidden, Neighbours, Node, Publishing, RelateLink, SeedFiftyToThree, SeedFourAndTwoLinks,
    SeedHiddenNeighbors, SeedTags, SetNodeLabel, Tag, TogglePairLinks, UnrelateLink, HIDDEN,
};

const SHARED: ScopeKey = ScopeKey::DEFAULT;

#[worth_query_decl::view(of = Node)]
struct Weight {
    weight: i64,
}

#[worth_query_decl::view(of = Tag)]
#[derive(Debug, Eq, PartialEq)]
struct Name {
    name: BoundedString<16>,
}

#[test]
fn missing_and_hidden_rows_are_absent_from_full_reads_and_keyed_projections() {
    let (_home, editor, reader) = graph_home();
    let (first, second, hidden, gone) = act(&editor, SeedTags {});
    act(&editor, DeleteTag { tag: gone });
    let pin = reader.pin().unwrap();
    assert_eq!(pin.get_row(first).unwrap().unwrap().name, text("first"));
    assert_eq!(pin.row(second).unwrap().name, text("second"));
    let mut expected = [
        (
            first,
            Name {
                name: text("first"),
            },
        ),
        (
            second,
            Name {
                name: text("second"),
            },
        ),
    ];
    expected.sort_by_key(|(id, _)| *id);
    for absent in [hidden, gone] {
        assert!(pin.get_row(absent).unwrap().is_none());
        assert!(matches!(pin.row(absent), Err(ref __e) if __e.not_found() == Some(absent.id())));
        let before = pin.rows_projected();
        let refs = [absent, expected[1].0, expected[0].0, expected[1].0];
        assert_eq!(pin.project_many::<Name>(&refs).unwrap(), expected);
        assert_eq!(pin.rows_projected() - before, 2);
    }
}

#[test]
fn fifty_sources_project_their_three_shared_targets_once() {
    let (_home, editor, reader) = graph_home();
    let (sources, targets) = act(&editor, SeedFiftyToThree {});
    let pin = reader.pin().unwrap();
    let mut sources = sources.to_vec();
    sources.reverse();
    sources.push(sources[0]);
    let batch = pin.neighbors_many::<Link, Label>(&sources, 50).unwrap();
    assert!(!batch.truncated());
    assert_eq!(batch.unique_targets().len(), 3);
    assert_eq!(pin.rows_projected(), 3);
    assert_eq!(pin.aspects_read().unwrap(), 3);
    for (i, &from) in sources[..50].iter().rev().enumerate() {
        let to = targets[i % 3];
        assert_eq!(batch.for_source(from), &[to]);
        assert_eq!(
            batch.target(to).unwrap().label.as_str(),
            format!("n{}", i % 3)
        );
    }
    assert!(batch.target(sources[0]).is_none());
    let limited = pin.neighbors_many::<Link, Label>(&sources, 49).unwrap();
    assert!(limited.truncated());
    sources.sort();
    sources.dedup();
    assert!(limited.for_source(sources[49]).is_empty());
    assert!(sources[..49]
        .iter()
        .all(|&s| limited.for_source(s).len() == 1));
    let incoming = pin.neighbors_in_many::<Link, Label>(&targets, 50).unwrap();
    assert_eq!(incoming.unique_targets(), sources);
    assert!(!incoming.truncated());
    for &source in &sources {
        let to = batch.for_source(source)[0];
        assert!(incoming.for_source(to).contains(&source));
    }
}

#[test]
fn hidden_neighbors_leave_the_visible_limit_and_projection_count_unchanged() {
    let observe = |hidden| {
        let (_home, editor, reader) = graph_home();
        let (v, h) = act(&editor, SeedHiddenNeighbors { hidden });
        let pin = reader.pin().unwrap();
        let mut answer = Vec::new();
        for rows in [0, 1, 2, 5] {
            let before = pin.rows_projected();
            let batch = pin.neighbors_many::<Link, Label>(&[v[0]], rows).unwrap();
            let count = pin.rows_projected() - before;
            let walk = pin.neighbors::<Link>(v[0], rows).unwrap();
            let ids: Vec<_> = walk.rows().map(|r| r.id().unwrap()).collect();
            assert_eq!(batch.for_source(v[0]), ids);
            assert_eq!(batch.unique_targets(), ids);
            assert_eq!(batch.truncated(), rows < 2);
            assert_eq!(batch.truncated(), walk.truncated());
            assert_eq!(count, u64::try_from(rows.min(2)).unwrap());
            let labels: Vec<_> = ids
                .iter()
                .map(|&id| batch.target(id).unwrap().label.clone())
                .collect();
            answer.push((ids, labels, count, batch.truncated()));
        }
        let mut refs = vec![v[2], v[1], v[2]];
        let weights = editor.pin().unwrap().project_many::<Weight>(&refs).unwrap();
        let mut ordered = [v[1], v[2]];
        ordered.sort();
        let expected = ordered.map(|id| (id, if id == v[1] { 10 } else { 20 }));
        assert_eq!(
            weights
                .into_iter()
                .map(|(id, row)| (id, row.weight))
                .collect::<Vec<_>>(),
            expected
        );
        refs.extend(h);
        let before = pin.rows_projected();
        let labels = pin.project_many::<Label>(&refs).unwrap();
        assert_eq!(pin.rows_projected() - before, 2);
        assert!(matches!(
            pin.project_many::<Weight>(&refs),
            Err(ref __e) if __e.code() == "HOST_WITHHELD"));
        (answer, labels)
    };
    assert_eq!(observe(20), observe(0));
}

#[test]
fn a_recipes_batch_is_moved_by_the_edges_and_rows_its_reader_sees() {
    use super::super::fixture::{observed, Memo};
    let (home, editor, reader) = graph_home();
    let v = act(
        &editor,
        InsertNodes {
            scope: SHARED,
            count: 2,
        },
    );
    let degree = || {
        let pin = reader.pin().unwrap();
        pin.once::<Degree>(Around::Out(v[0])).unwrap()
    };
    assert_eq!(degree(), 0);
    act(&editor, LinkNewHidden { from: v[0] });
    assert_eq!(observed(&home, degree), (0, Memo::Reused));
    act(
        &editor,
        RelateLink {
            from: v[0],
            to: v[1],
        },
    );
    assert_eq!(degree(), 1);
    act(
        &editor,
        UnrelateLink {
            from: v[0],
            to: v[1],
        },
    );
    assert_eq!(degree(), 0);
}

#[test]
fn persisted_owner_adjacency_observes_only_incident_disclosed_changes() {
    let observe = |hidden| {
        let (home, editor, reader) = graph_home();
        let v = act(
            &editor,
            InsertNodes {
                scope: SHARED,
                count: 4,
            },
        );
        let secret = act(
            &editor,
            InsertNodes {
                scope: HIDDEN,
                count: 1,
            },
        )[0];
        let total = std::cell::Cell::new(0);
        let read = || {
            let pin = reader.pin().unwrap();
            let (value, ran) = runs::<Graph, Degree, _>(&home, &pin, || {
                home.save::<Degree>(&pin, Around::Both(v[0])).unwrap()
            });
            total.set(total.get() + ran);
            (value, total.get())
        };
        let mut trace = vec![read()];
        act(
            &editor,
            TogglePairLinks {
                v0: v[0],
                secret,
                v2: v[2],
                v3: v[3],
                include_secret: hidden,
                add: true,
            },
        );
        trace.push(read());
        act(
            &editor,
            TogglePairLinks {
                v0: v[0],
                secret,
                v2: v[2],
                v3: v[3],
                include_secret: hidden,
                add: false,
            },
        );
        trace.push(read());
        act(
            &editor,
            RelateLink {
                from: v[0],
                to: v[1],
            },
        );
        trace.push(read());
        act(
            &editor,
            SetNodeLabel {
                node: v[1],
                label: text("updated"),
            },
        );
        trace.push(read());
        act(
            &editor,
            UnrelateLink {
                from: v[0],
                to: v[1],
            },
        );
        trace.push(read());
        act(
            &editor,
            RelateLink {
                from: v[1],
                to: v[0],
            },
        );
        trace.push(read());
        trace
    };
    let visible = observe(false);
    assert_eq!(
        visible,
        [(0, 1), (0, 1), (0, 1), (1, 2), (1, 3), (0, 3), (1, 4)]
    );
    assert_eq!(observe(true), visible);
}

#[test]
fn a_high_degree_projection_moves_its_owners() {
    let (home, editor, reader) = graph_home();
    let hub = act(
        &editor,
        InsertNodes {
            scope: SHARED,
            count: 1,
        },
    )[0];
    let loner = act(
        &editor,
        InsertNodes {
            scope: SHARED,
            count: 1,
        },
    )[0];
    // One changed neighbor moves 2,050 owners over 4,100 directed edges.
    let mut leaves = Vec::new();
    for _ in 0..10 {
        leaves.extend(act(&editor, AddStarLeaves { hub, count: 205 }));
    }
    let owner = leaves[0];
    let ask = |around: Around| {
        let pin = reader.pin().unwrap();
        runs::<Graph, Degree, _>(&home, &pin, || {
            home.save::<Degree>(&pin, around.clone()).unwrap()
        })
    };
    let direct = || ask(Around::Itself(owner)).0;
    let alone = || ask(Around::First(loner)).1;
    let projected = || ask(Around::After(owner)).0;
    assert_eq!(alone(), 1);
    assert_eq!(direct(), 1);
    act(
        &editor,
        SetNodeLabel {
            node: hub,
            label: text("before"),
        },
    );
    assert_eq!(direct(), 1);
    assert_eq!(projected(), 0);
    act(
        &editor,
        SetNodeLabel {
            node: hub,
            label: text("after"),
        },
    );
    assert_eq!(direct(), 1);
    assert_eq!(projected(), 1);
    assert_eq!(alone(), 0, "an owner without the neighbor stays warm");
}

#[test]
fn one_more_target_changes_truncation_but_leaves_the_id_prefix_alone() {
    use super::super::fixture::{observed, Memo};
    let (home, editor, reader) = graph_home();
    let mut v = act(
        &editor,
        InsertNodes {
            scope: SHARED,
            count: 3,
        },
    );
    // Append after the first target in identity order, independent of
    // the order in which the writer allocated the two handles.
    v.sort_unstable();
    act(
        &editor,
        RelateLink {
            from: v[0],
            to: v[1],
        },
    );
    let read = |batch: bool| {
        let around = if batch {
            Around::Truncated
        } else {
            Around::First
        };
        observed(&home, || {
            let pin = reader.pin().unwrap();
            pin.once::<Degree>(around(v[0])).unwrap()
        })
    };
    assert_eq!(read(true), (0, Memo::Produced));
    assert_eq!(read(false), (1, Memo::Produced));
    act(
        &editor,
        RelateLink {
            from: v[0],
            to: v[2],
        },
    );
    assert_eq!(read(true), (1, Memo::Produced));
    // The identity result also exposes completeness, even when this
    // consumer chooses to take only its prefix.
    assert_eq!(read(false), (1, Memo::Produced));
    assert_eq!(read(false), (1, Memo::Reused));
}

#[test]
fn a_named_answer_is_caused_by_the_neighbours_projected_in_either_direction() {
    let (home, editor, reader) = graph_home();
    let v = act(&editor, SeedFourAndTwoLinks {});
    let pin = reader.pin().unwrap();
    let asked = Publishing {
        around: v[0],
        shown: v[3],
    };
    assert_eq!(home.save::<Neighbours>(&pin, asked).unwrap(), 2);
    let budget = worth_query_ops::CausalBudget {
        max_nodes: 8,
        max_depth: 2,
    };
    let caused = |id| pin.impact(id, Node::LABEL, budget).unwrap().derived;
    let named = [(v[3].id(), Node::LABEL.id())];
    assert_eq!([caused(v[1]), caused(v[2])], [named, named]);
    assert!(caused(v[0]).is_empty());
}
