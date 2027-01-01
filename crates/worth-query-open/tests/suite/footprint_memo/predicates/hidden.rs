use super::*;

#[test]
fn crossing_the_frontier_limit_changes_work_only_for_the_operator() {
    let home = open(&RamDisk::new());
    let writer = principal(&home, "writer", EDITOR);
    let elsewhere = ScopeKey::named("private");
    grant(
        &home,
        ("private", writer),
        EDITOR,
        GrantTarget::Scope(elsewhere),
    );
    let writer = home.session(writer).unwrap();
    let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
    let hidden = edit(
        &writer,
        (0..66)
            .map(|_| ShopOp::InsertSolid {
                scope_raw: Some(elsewhere.get()),
                x_tenths: 0,
                height: 1,
            })
            .collect(),
    )
    .solids;
    let read = || {
        let pin = reader.pin().unwrap();
        pin.once::<Measure>(Look::Heights(hidden.to_vec())).unwrap()
    };
    assert_eq!(read(), 0);
    let lean = include_str!("../../../../../../proofs/lean/HostSoundness/ReadingDisclosure.lean");
    for n in numbers(definition(lean, "disclosureVector")) {
        let mut ops: Vec<_> = hidden
            .iter()
            .take(n as usize)
            .map(|&solid| ShopOp::SetSolidHeight {
                scope_raw: Some(elsewhere.get()),
                solid,
                height: n as i64 + 2,
            })
            .collect();
        ops.push(ShopOp::InsertNote { number: n });
        edit(&writer, ops);
        let diag = worth_query_ops::OpsHome::new(&home).diagnostics();
        let before = diag.reading_stats();
        assert_eq!(read(), 0);
        let after = diag.reading_stats();
        assert_eq!(after.admitted, before.admitted);
        assert_eq!(
            after.compared - before.compared,
            if n > 64 { 66 } else { n }
        );
    }
}

#[test]
fn the_seventeenth_confirmation_retires_only_the_earliest_span() {
    let home = open(&RamDisk::new());
    let writer = principal(&home, "writer", EDITOR);
    let elsewhere = ScopeKey::named("private");
    grant(
        &home,
        ("private", writer),
        EDITOR,
        GrantTarget::Scope(elsewhere),
    );
    let writer = home.session(writer).unwrap();
    let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
    let id = edit(
        &writer,
        vec![ShopOp::InsertSolid {
            scope_raw: Some(elsewhere.get()),
            x_tenths: 0,
            height: 1,
        }],
    )
    .solids[0];
    let first = reader.pin().unwrap();
    let read = |pin: &PinnedSnapshot<Shop>| pin.once::<Measure>(Look::Heights(vec![id])).unwrap();
    assert_eq!(read(&first), 0);
    let diag = worth_query_ops::OpsHome::new(&home).diagnostics();
    for n in 2..=17 {
        edit(
            &writer,
            vec![ShopOp::SetSolidHeight {
                scope_raw: Some(elsewhere.get()),
                solid: id,
                height: n,
            }],
        );
        assert_eq!(read(&reader.pin().unwrap()), 0);
        let before = diag.reading_stats();
        assert_eq!(read(&first), 0);
        assert_eq!(
            diag.reading_stats().compared - before.compared,
            u64::from(n == 17)
        );
    }
    assert_eq!(diag.reading_stats().admitted, 1);
}

#[test]
fn a_new_scope_grant_can_reveal_an_unchanged_row() {
    let home = open(&RamDisk::new());
    let writer = principal(&home, "writer", EDITOR);
    let private = ScopeKey::named("restricted");
    grant(
        &home,
        ("private", writer),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let writer = home.session(writer).unwrap();
    let id = edit(
        &writer,
        vec![ShopOp::InsertSolid {
            scope_raw: Some(private.get()),
            x_tenths: 0,
            height: 5,
        }],
    )
    .solids[0];
    let who = principal(&home, "reader", EDITOR);
    let reader = home.session(who).unwrap();
    let read = || {
        let pin = reader.pin().unwrap();
        pin.once::<Measure>(Look::Exist(vec![id])).unwrap()
    };
    assert_eq!(read(), 0);
    grant(
        &home,
        ("new reader", who),
        EDITOR,
        GrantTarget::Scope(private),
    );
    assert_eq!(read(), 1);
}

#[test]
fn spatial_edges_skip_disjoint_changes_but_include_stationary_projections() {
    let home = open(&RamDisk::new());
    let actor = principal(&home, "editor", EDITOR);
    let writer = home.session(actor).unwrap();
    let seeded = edit(
        &writer,
        vec![
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 0,
                height: 1,
            },
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 20,
                height: 1,
            },
        ],
    );
    let (inside, outside) = (seeded.solids[0], seeded.solids[1]);
    let read = || {
        let pin = writer.pin().unwrap();
        pin.once::<Measure>(Look::Probe).unwrap()
    };
    assert_eq!(read(), 1);
    let diag = worth_query_ops::OpsHome::new(&home).diagnostics();
    let before = diag.reading_stats();
    edit(
        &writer,
        vec![ShopOp::SetSolidHeight {
            scope_raw: None,
            solid: outside,
            height: 3,
        }],
    );
    assert_eq!(read(), 1);
    assert_eq!(diag.reading_stats().compared, before.compared);
    edit(
        &writer,
        vec![ShopOp::SetSolidHeight {
            scope_raw: None,
            solid: inside,
            height: 4,
        }],
    );
    assert_eq!(read(), 4);
    assert_eq!(diag.reading_stats().compared, before.compared + 1);
}

#[test]
fn a_newer_old_pin_variant_does_not_expose_a_hidden_edit() {
    let world = |cross| {
        let home = open(&RamDisk::new());
        let writer = principal(&home, "writer", EDITOR);
        let scope = ScopeKey::named("private");
        grant(
            &home,
            ("private", writer),
            EDITOR,
            GrantTarget::Scope(scope),
        );
        let writer = home.session(writer).unwrap();
        let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
        let hidden = edit(
            &writer,
            vec![ShopOp::InsertSolid {
                scope_raw: Some(scope.get()),
                x_tenths: 0,
                height: 1,
            }],
        )
        .solids[0];
        let old = reader.pin().unwrap();
        let public = edit(
            &writer,
            vec![ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 10,
                height: 2,
            }],
        )
        .solids[0];
        let read = |pin: &PinnedSnapshot<Shop>| {
            let both = Look::Exist(vec![public, hidden]);
            pin.once::<Measure>(both).unwrap()
        };
        assert_eq!(read(&reader.pin().unwrap()), 1);
        assert_eq!(read(&old), 0);
        let mut ops = Vec::new();
        if cross {
            ops.push(ShopOp::SetSolidHeight {
                scope_raw: Some(scope.get()),
                solid: hidden,
                height: 3,
            });
        }
        ops.push(ShopOp::InsertNote { number: 3 });
        edit(&writer, ops);
        assert_eq!(read(&reader.pin().unwrap()), 1);
        worth_query_ops::OpsHome::new(&home).memo_stats().unwrap()
    };
    assert_eq!(world(false), world(true));
}

/// One reading of 65,537 distinct boxes, more than it may record apart, and
/// how often it ran. The recipe itself checks that it leaves the whole index
/// as its only recorded read.
fn overflowing_boxes(home: &Home<Shop>, reader: &Session<Shop>) -> (u64, u64) {
    let (ran, hits) = saved(home, &reader.pin().unwrap(), Look::Boxes(65_537));
    (hits, ran)
}

#[test]
fn empty_spatial_probes_release_operands_and_track_an_insert() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "reader", EDITOR);
    let first = overflowing_boxes(&home, &home.session(who).unwrap());
    assert_eq!(first, (0, 1));
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let writer = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let reader = home.session(who).unwrap();
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    let read = || overflowing_boxes(&home, &reader);
    assert_eq!(read(), (0, 0));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
        writes
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .read_units,
        1
    );
    edit(
        &writer,
        vec![ShopOp::InsertSolid {
            scope_raw: None,
            x_tenths: 10,
            height: 1,
        }],
    );
    assert_eq!([read(), read()], [(1, 1), (1, 0)]);
}

#[test]
fn empty_spatial_probes_release_operands_and_track_an_owner_move() {
    let home = open(&RamDisk::new());
    let actor = principal(&home, "writer", EDITOR);
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("private", actor),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let writer = home.session(actor).unwrap();
    let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
    let id = edit(
        &writer,
        vec![ShopOp::InsertSolid {
            scope_raw: None,
            x_tenths: 10,
            height: 1,
        }],
    )
    .solids[0];
    let read = || overflowing_boxes(&home, &reader);
    assert_eq!([read(), read()], [(1, 1), (1, 0)]);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .read_units,
        1
    );
    edit(
        &writer,
        vec![ShopOp::MoveSolidScope {
            solid: id,
            scope_raw: private.get(),
        }],
    );
    assert_eq!([read(), read()], [(0, 1), (0, 0)]);
}
