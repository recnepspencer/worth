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
    let hidden = edit(&writer, |d| {
        (0..66)
            .map(|_| d.in_scope(elsewhere).insert(solid(0., 1)))
            .collect::<Result<Vec<_>, _>>()
    });
    let read = || {
        let pin = reader.pin().unwrap();
        pin.once::<Measure>(Look::Heights(hidden.clone())).unwrap()
    };
    assert_eq!(read(), 0);
    let lean = include_str!("../../../../../../proofs/lean/HostSoundness/ReadingDisclosure.lean");
    for n in numbers(definition(lean, "disclosureVector")) {
        edit(&writer, |d| {
            for &id in hidden.iter().take(n as usize) {
                d.in_scope(elsewhere).set(id, Solid::HEIGHT, n as i64 + 2)?;
            }
            d.insert(Note { number: n })?;
            Ok(())
        });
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
    let id = edit(&writer, |d| d.in_scope(elsewhere).insert(solid(0., 1)));
    let first = reader.pin().unwrap();
    let read = |pin: &PinnedSnapshot<Shop>| pin.once::<Measure>(Look::Heights(vec![id])).unwrap();
    assert_eq!(read(&first), 0);
    let diag = worth_query_ops::OpsHome::new(&home).diagnostics();
    for n in 2..=17 {
        edit(&writer, |d| d.in_scope(elsewhere).set(id, Solid::HEIGHT, n));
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
    let id = edit(&writer, |d| d.in_scope(private).insert(solid(0., 5)));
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
    let (inside, outside) = edit(&writer, |d| {
        Ok((d.insert(solid(0., 1))?, d.insert(solid(2., 1))?))
    });
    let read = || {
        let pin = writer.pin().unwrap();
        pin.once::<Measure>(Look::Probe).unwrap()
    };
    assert_eq!(read(), 1);
    let diag = worth_query_ops::OpsHome::new(&home).diagnostics();
    let before = diag.reading_stats();
    edit(&writer, |d| d.set(outside, Solid::HEIGHT, 3));
    assert_eq!(read(), 1);
    assert_eq!(diag.reading_stats().compared, before.compared);
    edit(&writer, |d| d.set(inside, Solid::HEIGHT, 4));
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
        let hidden = edit(&writer, |d| d.in_scope(scope).insert(solid(0., 1)));
        let old = reader.pin().unwrap();
        let public = edit(&writer, |d| d.insert(solid(1., 2)));
        let read = |pin: &PinnedSnapshot<Shop>| {
            let both = Look::Exist(vec![public, hidden]);
            pin.once::<Measure>(both).unwrap()
        };
        assert_eq!(read(&reader.pin().unwrap()), 1);
        assert_eq!(read(&old), 0);
        edit(&writer, |d| {
            if cross {
                d.in_scope(scope).set(hidden, Solid::HEIGHT, 3)?;
            }
            d.insert(Note { number: 3 })?;
            Ok(())
        });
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
    edit(&writer, |d| d.insert(solid(1., 1)));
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
    let id = edit(&writer, |d| d.insert(solid(1., 1)));
    let read = || overflowing_boxes(&home, &reader);
    assert_eq!([read(), read()], [(1, 1), (1, 0)]);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .read_units,
        1
    );
    edit(&writer, |d| d.move_scope(id, private));
    assert_eq!([read(), read()], [(0, 1), (0, 0)]);
}
