//! Real publication interleavings for the dynamic Lean footprint vector.
use super::fixture::{entrant, SCOPE};
use super::live_footprints::{insert, set, world, Account, World};
use super::ordered_demands::program::{apply, assembly, f, workers, AssemblyOp, Contact};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use worth_query_host::{grant_named, GrantTarget, Live};

fn counter() -> (Arc<AtomicU64>, impl Fn() + Send + Sync + 'static) {
    let calls = Arc::new(AtomicU64::new(0));
    let shared = calls.clone();
    (calls, move || {
        shared.fetch_add(1, SeqCst);
    })
}

#[test]
fn edge_only_links_and_unlinks_wake_only_the_recorded_endpoint() {
    let (_, s) = assembly(workers(0));
    let solid = |x| AssemblyOp::InsertSolid {
        scope: None,
        x: f(x),
        height: 2,
    };
    let rows = apply(&s, vec![solid(1.), solid(2.)]);
    let (a, b) = (rows[0], rows[1]);
    let (out, wake) = counter();
    let mut outgoing = s
        .watch_sample(
            move |r, _| {
                r.neighbor_ids::<Contact>(a, 8)
                    .map(worth_query_host::NeighborIds::into_prefix)
            },
            wake,
        )
        .unwrap();
    let (incoming, wake) = counter();
    let mut reverse = s
        .watch_sample(
            move |r, _| {
                r.neighbor_ids_in::<Contact>(b, 8)
                    .map(worth_query_host::NeighborIds::into_prefix)
            },
            wake,
        )
        .unwrap();
    assert_eq!(outgoing.poll().unwrap(), Live::Value(vec![]));
    assert_eq!(reverse.poll().unwrap(), Live::Value(vec![]));
    apply(&s, vec![AssemblyOp::RelateContact { from: a, to: b }]);
    let linked = out.load(SeqCst);
    let back = incoming.load(SeqCst);
    assert_eq!(outgoing.poll().unwrap(), Live::Value(vec![b]));
    assert_eq!(reverse.poll().unwrap(), Live::Value(vec![a]));
    apply(&s, vec![AssemblyOp::UnrelateContact { from: a, to: b }]);
    let removed = out.load(SeqCst) - linked;
    assert_eq!(outgoing.poll().unwrap(), Live::Value(vec![]));
    assert_eq!(reverse.poll().unwrap(), Live::Value(vec![]));
    apply(&s, vec![AssemblyOp::RelateContact { from: b, to: a }]);
    assert_eq!(outgoing.poll().unwrap(), Live::Pending(None));
    assert_eq!(reverse.poll().unwrap(), Live::Pending(None));
    assert_eq!(
        [linked, removed, out.load(SeqCst) - linked - removed, back],
        vector()[..4]
    );
}

fn vector() -> Vec<u64> {
    let model = include_str!("../../../../proofs/lean/live_footprint/LiveFootprint.lean");
    model
        .split_once("def dynamicVector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|s| s.trim().parse().unwrap())
        .collect()
}

#[test]
fn a_write_to_the_new_target_before_installation_forces_a_fresh_read() {
    let World { editor, viewer, .. } = world();
    let choose = insert(&editor, "selector", 1);
    let a = insert(&editor, "A", 10);
    let b = insert(&editor, "B", 20);
    let (wakes, wake) = counter();
    let mut watch = viewer
        .watch_sample(
            move |r, _| {
                let target = if r.field(choose, Account::RANK)?.present() == Some(1) {
                    a
                } else {
                    b
                };
                Ok(r.field(target, Account::RANK)?.present())
            },
            wake,
        )
        .unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Value(Some(10)));
    set(&editor, choose, Account::RANK, 2);
    let candidate = watch.frames().unwrap();
    let before = wakes.load(SeqCst);
    std::thread::scope(|s| {
        s.spawn(|| set(&editor, b, Account::RANK, 21));
    });
    assert_eq!(wakes.load(SeqCst), before, "B is outside the old footprint");
    let raced = candidate.accept().unwrap();
    assert_eq!(raced, Live::Value(Some(21)));
    let prior = wakes.load(SeqCst);
    set(&editor, a, Account::RANK, 11);
    let retired = wakes.load(SeqCst) - prior;
    set(&editor, b, Account::RANK, 22);
    let installed = wakes.load(SeqCst) - prior - retired;
    assert_eq!(watch.poll().unwrap(), Live::Value(Some(22)));
    // Leave the renderer holding a new candidate. The old target still
    // owes a wake until the handoff has been validated.
    set(&editor, choose, Account::RANK, 1);
    let offered = watch.frames().unwrap();
    let prior = wakes.load(SeqCst);
    set(&editor, b, Account::RANK, 23);
    let held = wakes.load(SeqCst) - prior;
    assert_eq!(offered.accept().unwrap(), Live::Value(Some(11)));
    assert_eq!(
        [
            u64::from(raced == Live::Value(Some(21))),
            held,
            retired,
            installed
        ],
        vector()[4..8]
    );
}

#[test]
fn hidden_edits_are_silent_and_revocation_discards_an_evaluated_answer() {
    let twin = |write| {
        let World {
            home,
            editor,
            viewer,
            ..
        } = world();
        let row = insert(&editor, "private", 4);
        let hidden = home.session(entrant(&home, "supplier")).unwrap();
        let (calls, wake) = counter();
        let mut supplier = hidden
            .watch_sample(move |r, _| Ok(r.field(row, Account::RANK)?.present()), wake)
            .unwrap();
        assert_eq!(supplier.poll().unwrap(), Live::Value(None));
        if write {
            set(&editor, row, Account::RANK, 99);
        }
        let quiet = supplier.poll().unwrap();
        let mut reader = viewer
            .watch_sample(
                move |r, _| Ok(r.field(row, Account::RANK)?.present()),
                || {},
            )
            .unwrap();
        let candidate = reader.frames().unwrap();
        if write {
            set(&editor, row, Account::RANK, 100);
        }
        home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), grant_named(b"viewer")))
            .unwrap();
        let mut bytes = Vec::new();
        let released = candidate.accept().unwrap();
        if let Live::Value(Some(value)) = released {
            bytes.extend(value.to_le_bytes());
        }
        assert_eq!(released, Live::Withdrawn);
        (calls.load(SeqCst), quiet, bytes)
    };
    let baseline = twin(false);
    assert_eq!(baseline, (0, Live::Pending(None), vec![]));
    assert_eq!(twin(true), baseline);
}

#[test]
fn abandoning_a_renderer_turn_never_acknowledges_a_value_or_withdrawal() {
    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let row = insert(&editor, "visible", 1);
    let open = || {
        viewer
            .watch_sample(
                move |r, _| Ok(r.field(row, Account::RANK)?.present()),
                || {},
            )
            .unwrap()
    };
    let mut reader = open();
    drop(reader.frames().unwrap());
    assert_eq!(reader.poll().unwrap(), Live::Value(Some(1)));
    let mut other = open();
    assert_eq!(other.poll().unwrap(), Live::Value(Some(1)));
    let quiet = other.frames().unwrap();
    home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), grant_named(b"viewer")))
        .unwrap();
    assert_eq!(quiet.accept().unwrap(), Live::Withdrawn);
    drop(reader.frames().unwrap());
    assert_eq!(reader.poll().unwrap(), Live::Withdrawn);
}

#[test]
fn continuous_hidden_publication_cannot_delay_the_first_disclosed_value() {
    use std::sync::mpsc::{channel, Sender};
    let World { editor, home, .. } = world();
    let row = insert(&editor, "hidden", 0);
    let hidden = home.session(entrant(&home, "supplier")).unwrap();
    let (wakes, wake) = counter();
    std::thread::scope(|threads| {
        let (request, edits) = channel::<Sender<()>>();
        threads.spawn(move || {
            // Finish one hidden publication inside every evaluation, including
            // any retries. Dropping the watch closes the request channel.
            for (rank, done) in (1..).zip(edits) {
                set(&editor, row, Account::RANK, rank);
                done.send(()).unwrap();
            }
        });
        let mut watch = hidden
            .watch_sample(
                move |r, _| {
                    let rank = r.field(row, Account::RANK)?.present();
                    let (done, published) = channel();
                    request.send(done).unwrap();
                    published.recv().unwrap();
                    Ok(rank)
                },
                wake,
            )
            .unwrap();
        assert_eq!(watch.poll().unwrap(), Live::Value(None));
        assert_eq!(wakes.load(SeqCst), 0);
    });
}

#[test]
fn moving_an_endpoint_retracts_and_restores_a_surviving_edge_in_either_direction() {
    use super::graph_walks::program::{
        act, graph_home, Link, MoveNodeScope, SeedTwoLinked, HIDDEN,
    };
    let placements: [u64; 2] = vector()[8..10].try_into().unwrap();
    for (incoming, expected) in [false, true].into_iter().zip(placements) {
        let (_home, editor, reader) = graph_home();
        let rows = act(&editor, SeedTwoLinked {});
        let (owner, other) = if incoming {
            (rows[1], rows[0])
        } else {
            (rows[0], rows[1])
        };
        let (wakes, wake) = counter();
        let mut watch = reader
            .watch_sample(
                move |r, _| {
                    if incoming {
                        r.neighbor_ids_in::<Link>(owner, 8)
                            .map(worth_query_host::NeighborIds::into_prefix)
                    } else {
                        r.neighbor_ids::<Link>(owner, 8)
                            .map(worth_query_host::NeighborIds::into_prefix)
                    }
                },
                wake,
            )
            .unwrap();
        assert_eq!(watch.poll().unwrap(), Live::Value(vec![other]));
        act(
            &editor,
            MoveNodeScope {
                node: other,
                scope: HIDDEN,
            },
        );
        assert_eq!(wakes.load(SeqCst), expected);
        assert_eq!(watch.poll().unwrap(), Live::Value(vec![]));
        act(
            &editor,
            MoveNodeScope {
                node: other,
                scope: SCOPE,
            },
        );
        assert_eq!(wakes.load(SeqCst), 2 * expected);
        assert_eq!(watch.poll().unwrap(), Live::Value(vec![other]));
    }
}

#[test]
fn a_left_pair_watch_tracks_only_its_partners_entering_and_leaving() {
    use super::witnessed_rows::{
        pairs::{cube, FindNear, Shop},
        OWNERS,
    };
    use worth_query_host::PairQuery;

    let shop = Shop::new();
    let at = |x| cube([x, 0., 0.], 1.);
    let blocks = shop.insert(&[
        (OWNERS[0], at(0.)),
        (OWNERS[1], at(10.)),
        (OWNERS[2], at(20.)),
    ]);
    let (left, partner, other) = (blocks[0], blocks[1], blocks[2]);
    let (wakes, wake) = counter();
    let mut watch = shop
        .author
        .watch_sample(
            move |r, _| {
                let (rows, gaps) = r.pairs::<FindNear>(PairQuery::Left(left))?.into_parts();
                Ok((rows.len(), gaps.len()))
            },
            wake,
        )
        .unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Value((0, 0)));

    // No positive row exists on the first read. Only the empty side
    // posting can find the first pair. Then create a pair elsewhere.
    let mut actual = Vec::new();
    for (block, x, answer) in [
        (partner, 1., Live::Value((1, 0))),
        (partner, 10., Live::Value((0, 0))),
        (other, 11., Live::Pending(None)),
    ] {
        shop.place(block, at(x));
        actual.push(wakes.swap(0, SeqCst));
        assert_eq!(watch.poll().unwrap(), answer);
    }
    assert_eq!(actual, vector()[10..13]);
}

#[test]
fn a_name_transfer_wakes_resolution_and_both_holder_lookups() {
    use super::fixture::{principal, OWNER};
    use super::frozen_class::{open, CreateRows, NameTwoNotes, PreserveName};
    use worth_query_decl::InlineBytes;
    use worth_query_host::{NameSelection, ResolvedName};
    use worth_query_open::RamDisk;

    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let [from, to, other] = std::array::from_fn(|_| s.act_ephemeral(CreateRows {}).unwrap().note);
    let (name, untouched) = s
        .act_ephemeral(NameTwoNotes {
            first_note: from,
            second_note: other,
        })
        .unwrap();
    let (hits, wake) = counter();
    let mut resolution = s
        .watch_sample(move |r, _| r.resolve_name(name, NameSelection::Exact), wake)
        .unwrap();
    assert_eq!(
        resolution.poll().unwrap(),
        Live::Value(ResolvedName::Exact(from.id()))
    );
    let mut holders = [from, to, other].map(|row| {
        let (calls, wake) = counter();
        let watch = s
            .watch_sample(move |r, _| r.name_of(row.id()), wake)
            .unwrap();
        (calls, watch)
    });
    for ((_, watch), held) in holders.iter_mut().zip([Some(name), None, Some(untouched)]) {
        assert_eq!(watch.poll().unwrap(), Live::Value(held));
    }

    // All three notes survive unchanged. Only the persistent name moves.
    s.act(PreserveName {
        slot: 10,
        target_bytes: InlineBytes::new(to.id().to_le_bytes()).unwrap(),
    })
    .unwrap();
    let mut actual = vec![hits.load(SeqCst)];
    assert_eq!(
        resolution.poll().unwrap(),
        Live::Value(ResolvedName::Exact(to.id()))
    );
    for ((calls, mut watch), answer) in holders.into_iter().zip([
        Live::Value(None),
        Live::Value(Some(name)),
        Live::Pending(None),
    ]) {
        actual.push(calls.load(SeqCst));
        assert_eq!(watch.poll().unwrap(), answer);
    }
    assert_eq!(actual, vector()[13..17]);
}

#[test]
fn a_spatial_miss_still_wakes_an_independent_point_on_the_same_table() {
    use super::witnessed_rows::{
        pairs::{cube, Areas, Block, Shop},
        OWNERS,
    };
    let shop = Shop::new();
    let at = |x| cube([x, 0., 0.], 1.);
    let outside = shop.insert(&[(OWNERS[0], at(10.))])[0];
    let (hits, wake) = counter();
    let mut mixed = shop
        .author
        .watch_sample(
            move |r, _| {
                Ok((
                    r.probe::<Areas>(at(0.))?.len(),
                    r.field(outside, Block::AREA)?.present(),
                ))
            },
            wake,
        )
        .unwrap();
    let (misses, wake) = counter();
    let mut area = shop
        .author
        .watch_sample(move |r, _| Ok(r.probe::<Areas>(at(0.))?.len()), wake)
        .unwrap();
    assert_eq!(mixed.poll().unwrap(), Live::Value((0, Some(at(10.)))));
    assert_eq!(area.poll().unwrap(), Live::Value(0));
    shop.place(outside, at(20.));
    let expected = vector();
    assert_eq!(hits.load(SeqCst), expected[17]);
    assert_eq!(misses.load(SeqCst), expected[19]);
    assert_eq!(mixed.poll().unwrap(), Live::Value((0, Some(at(20.)))));
    assert_eq!(area.poll().unwrap(), Live::Pending(None));
}
