//! One projection per distinct visible target, with per-source attribution.
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::{BoundedString, WorthProjection, WorthRelation};
use worth_query_host::{Error, Reading, ScopeKey};

use super::super::fixture::text;
use super::program::{edit, graph_home, nodes, Degree, Link, Node, Tag, HIDDEN};

const SHARED: ScopeKey = ScopeKey::DEFAULT;

#[derive(Debug, Eq, PartialEq, WorthProjection)]
#[worth(of = Node)]
pub(super) struct Label {
    pub(super) label: BoundedString<16>,
}

#[derive(WorthProjection)]
#[worth(of = Node)]
struct Weight {
    weight: i64,
}

#[derive(Debug, Eq, PartialEq, WorthProjection)]
#[worth(of = Tag)]
struct Name {
    name: BoundedString<16>,
}

#[test]
fn missing_and_hidden_rows_are_absent_from_full_reads_and_keyed_projections() {
    let (_home, editor, reader) = graph_home();
    let (first, second, hidden, gone) = edit(&editor, |w| {
        let mut tag = |scope, name| w.in_scope(scope).insert(Tag { name: text(name) });
        Ok((
            tag(SHARED, "first")?,
            tag(SHARED, "second")?,
            tag(HIDDEN, "hidden")?,
            tag(SHARED, "gone")?,
        ))
    });
    edit(&editor, |w| w.delete(gone));
    let pin = reader.pin().unwrap();
    assert_eq!(pin.get(first).unwrap().unwrap().name, text("first"));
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
        assert!(pin.get(absent).unwrap().is_none());
        assert!(matches!(pin.row(absent), Err(Error::NotFound(id)) if id == absent.id()));
        let before = pin.rows_projected();
        let refs = [absent, expected[1].0, expected[0].0, expected[1].0];
        assert_eq!(pin.project_many::<Name>(&refs).unwrap(), expected);
        assert_eq!(pin.rows_projected() - before, 2);
    }
}

#[test]
fn fifty_sources_project_their_three_shared_targets_once() {
    let (_home, editor, reader) = graph_home();
    let (mut sources, targets) = edit(&editor, |w| {
        let sources = nodes(w, SHARED, 50)?;
        let targets = nodes(w, SHARED, 3)?;
        for (i, &from) in sources.iter().enumerate() {
            w.relate::<Link>(from, targets[i % 3])?;
        }
        Ok((sources, targets))
    });
    let pin = reader.pin().unwrap();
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
        let (v, h) = edit(&editor, |w| {
            let v = nodes(w, SHARED, 3)?;
            let h = nodes(w, HIDDEN, hidden)?;
            for &to in v[1..].iter().chain(&h) {
                w.relate::<Link>(v[0], to)?;
            }
            Ok((v, h))
        });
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
            Err(Error::Withheld { field: "weight" })
        ));
        (answer, labels)
    };
    assert_eq!(observe(20), observe(0));
}

#[test]
fn confined_batches_respect_named_rows_and_refresh_on_edge_changes() {
    use super::super::fixture::{observed, Memo};
    let (home, editor, reader) = graph_home();
    let v = edit(&editor, |w| nodes(w, SHARED, 2));
    let degree = || {
        reader
            .pin()
            .unwrap()
            .ask_once::<Degree>(Reading::whole_tables(b"degree"), |c, _| {
                let batch = c.neighbors_many::<Link, Label>(&[v[0]], 5)?;
                Ok(u64::try_from(c.project_many::<Label>(batch.unique_targets())?.len()).unwrap())
            })
            .unwrap()
    };
    assert_eq!(degree(), 0);
    edit(&editor, |w| {
        let hidden = nodes(w, HIDDEN, 1)?;
        w.relate::<Link>(v[0], hidden[0])
    });
    assert_eq!(observed(&home, degree), (0, Memo::Reused));
    edit(&editor, |w| w.relate::<Link>(v[0], v[1]));
    assert_eq!(degree(), 1);
    edit(&editor, |w| w.unrelate::<Link>(v[0], v[1]));
    assert_eq!(degree(), 0);
    let pin = reader.pin().unwrap();
    let rows = [v[0].id()];
    let limited = Reading::for_rows(b"named", &rows);
    let refused = pin.ask_once::<Degree>(limited, |c, _| {
        c.project_many::<Label>(&v)?;
        Ok(0)
    });
    assert!(matches!(refused, Err(Error::OutsideFootprint { .. })));
    let refused = pin.ask_once::<Degree>(limited, |c, _| {
        c.neighbors_in_many::<Link, Label>(&[v[0]], 1)?;
        Ok(0)
    });
    assert!(matches!(refused, Err(Error::OutsideFootprint { .. })));
}

#[test]
fn persisted_owner_adjacency_observes_only_incident_disclosed_changes() {
    let observe = |hidden| {
        let (home, editor, reader) = graph_home();
        let v = edit(&editor, |w| nodes(w, SHARED, 4));
        let secret = edit(&editor, |w| nodes(w, HIDDEN, 1))[0];
        let ids = [v[0].id()];
        let reading = Reading::for_relation_owners(Link::RELATION, &ids).inputs(b"degree");
        let pin = reader.pin().unwrap();
        let refused = home.save::<Degree>(&pin, reading, |c, _| {
            c.neighbors_many::<Link, Label>(&[v[0], v[1]], 5)?;
            Ok(0)
        });
        assert!(matches!(refused, Err(Error::OutsideFootprint { .. })));
        let calls = std::cell::Cell::new(0);
        let read = || {
            let value = home
                .save::<Degree>(&reader.pin().unwrap(), reading, |c, _| {
                    calls.set(calls.get() + 1);
                    let out = c.neighbors_many::<Link, Label>(&[v[0]], 5)?;
                    let incoming = c.neighbors_in_many::<Link, Label>(&[v[0]], 5)?;
                    Ok(
                        u64::try_from(out.unique_targets().len() + incoming.unique_targets().len())
                            .unwrap(),
                    )
                })
                .unwrap();
            (value, calls.get())
        };
        let mut trace = vec![read()];
        edit(&editor, |w| {
            if hidden {
                w.relate::<Link>(v[0], secret)?;
            }
            w.relate::<Link>(v[2], v[3])
        });
        trace.push(read());
        edit(&editor, |w| {
            if hidden {
                w.unrelate::<Link>(v[0], secret)?;
            }
            w.unrelate::<Link>(v[2], v[3])
        });
        trace.push(read());
        edit(&editor, |w| w.relate::<Link>(v[0], v[1]));
        trace.push(read());
        edit(&editor, |w| w.set(v[1], Node::LABEL, text("updated")));
        trace.push(read());
        edit(&editor, |w| w.unrelate::<Link>(v[0], v[1]));
        trace.push(read());
        edit(&editor, |w| w.relate::<Link>(v[1], v[0]));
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
    let hub = edit(&editor, |w| Ok(nodes(w, SHARED, 1)?[0]));
    let loner = edit(&editor, |w| Ok(nodes(w, SHARED, 1)?[0]));
    // One changed neighbor moves 2,050 owners over 4,100 directed edges.
    let mut leaves = Vec::new();
    for _ in 0..10 {
        leaves.extend(edit(&editor, |w| {
            let group = nodes(w, SHARED, 205)?;
            for &leaf in &group {
                w.relate::<Link>(hub, leaf)?;
                w.relate::<Link>(leaf, hub)?;
            }
            Ok(group)
        }));
    }
    let owner = leaves[0];
    let ids = [owner.id()];
    let direct = || {
        reader
            .pin()
            .unwrap()
            .ask_once::<Degree>(Reading::for_rows(b"direct", &ids), |c, _| {
                Ok(u64::from(c.exists(owner)?))
            })
            .unwrap()
    };
    let alone = || {
        let (runs, ids) = (std::cell::Cell::new(0), [loner.id()]);
        reader
            .pin()
            .unwrap()
            .ask_once::<Degree>(
                Reading::for_relation_owners(Link::RELATION, &ids),
                |c, _| {
                    runs.set(1);
                    Ok(c.neighbors::<Link>(loner, 1)?.len() as u64)
                },
            )
            .unwrap();
        runs.get()
    };
    assert_eq!(alone(), 1);
    let projected = || {
        home.save::<Degree>(
            &reader.pin().unwrap(),
            Reading::for_relation_owners(Link::RELATION, &ids),
            |c, _| {
                let batch = c.neighbors_many::<Link, Label>(&[owner], 1)?;
                Ok(u64::from(
                    batch.target(hub).unwrap().label.as_str() == "after",
                ))
            },
        )
        .unwrap()
    };
    assert_eq!(direct(), 1);
    edit(&editor, |w| w.set(hub, Node::LABEL, text("before")));
    assert_eq!(direct(), 1);
    assert_eq!(projected(), 0);
    edit(&editor, |w| w.set(hub, Node::LABEL, text("after")));
    assert_eq!(direct(), 1);
    assert_eq!(projected(), 1);
    assert_eq!(alone(), 0, "an owner without the neighbor stays warm");
}

#[test]
fn one_more_target_changes_truncation_but_leaves_the_id_prefix_alone() {
    use super::super::fixture::{observed, Memo};
    let (home, editor, reader) = graph_home();
    let v = edit(&editor, |w| nodes(w, SHARED, 3));
    edit(&editor, |w| w.relate::<Link>(v[0], v[1]));
    let ids = [v[0].id()];
    let read = |batch: bool| {
        observed(&home, || {
            let pin = reader.pin().unwrap();
            let reading = Reading::for_relation_owners(Link::RELATION, &ids);
            if batch {
                pin.ask_once::<Degree>(reading, |c, _| {
                    Ok(u64::from(
                        c.neighbors_many::<Link, Label>(&[v[0]], 1)?.truncated(),
                    ))
                })
                .unwrap()
            } else {
                pin.ask_once::<Degree>(
                    Reading::for_relation_owners(Link::RELATION, &[v[0].id(), v[2].id()]),
                    |c, _| Ok(c.neighbors::<Link>(v[0], 1)?.len() as u64),
                )
                .unwrap()
            }
        })
    };
    assert_eq!(read(true), (0, Memo::Produced));
    assert_eq!(read(false), (1, Memo::Produced));
    edit(&editor, |w| w.relate::<Link>(v[0], v[2]));
    assert_eq!(read(true), (1, Memo::Produced));
    assert_eq!(read(false), (1, Memo::Reused));
}

#[test]
fn a_named_answer_is_caused_by_the_neighbours_projected_in_either_direction() {
    let (home, editor, reader) = graph_home();
    let v = edit(&editor, |w| {
        let v = nodes(w, SHARED, 4)?;
        w.relate::<Link>(v[0], v[1])?;
        w.relate::<Link>(v[2], v[0])?;
        Ok(v)
    });
    let pin = reader.pin().unwrap();
    let reading = Reading::whole_tables(b"named").publishes(v[3], Node::LABEL);
    home.save::<Degree>(&pin, reading, |c, _| {
        c.neighbors_many::<Link, Label>(&v[..1], 5)?;
        c.neighbors_in_many::<Link, Label>(&v[..1], 5)?;
        Ok(2)
    })
    .unwrap();
    let budget = worth_query_host::CausalBudget {
        max_nodes: 8,
        max_depth: 2,
    };
    let caused = |id| pin.impact(id, Node::LABEL, budget).unwrap().derived;
    let named = [(v[3].id(), Node::LABEL.id())];
    assert_eq!([caused(v[1]), caused(v[2])], [named, named]);
    assert!(caused(v[0]).is_empty());
}
