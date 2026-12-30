use super::*;
use crate::suite::one_job::{DemandOnce, PersistOnce};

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
    let ids: Vec<_> = hidden.iter().map(|id| id.id()).collect();
    let read = || {
        reader
            .pin()
            .unwrap()
            .ask_once::<Measure>(Reading::for_rows(b"hidden", &ids), |r, _| {
                let mut count = 0;
                for id in &hidden {
                    count += u64::from(r.field(*id, Solid::HEIGHT)?.present().is_some());
                }
                Ok(count)
            })
            .unwrap()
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
        let diag = home.diagnostics();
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
    let read = |pin: &worth_query_host::PinnedSnapshot<Shop>| {
        pin.ask_once::<Measure>(Reading::for_rows(b"one", &[id.id()]), |r, _| {
            Ok(u64::from(r.field(id, Solid::HEIGHT)?.present().is_some()))
        })
        .unwrap()
    };
    assert_eq!(read(&first), 0);
    let diag = home.diagnostics();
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
        reader
            .pin()
            .unwrap()
            .ask_once::<Measure>(Reading::for_rows(b"access", &[id.id()]), |r, _| {
                Ok(u64::from(r.exists(id)?))
            })
            .unwrap()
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
        writer
            .pin()
            .unwrap()
            .ask_once::<Measure>(Reading::for_rows(b"area", &[]).with_queries(), probe)
            .unwrap()
    };
    assert_eq!(read(), 1);
    let diag = home.diagnostics();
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
        let read = |pin: &worth_query_host::PinnedSnapshot<Shop>| {
            pin.ask_once::<Measure>(
                Reading::for_rows(b"both", &[hidden.id(), public.id()]),
                |r, _| Ok(u64::from(r.exists(public)?) + u64::from(r.exists(hidden)?)),
            )
            .unwrap()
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
        home.memo_stats().unwrap()
    };
    assert_eq!(world(false), world(true));
}

/// One reading of 65,537 distinct boxes, more than it may record apart.
/// Every run must leave the whole index as its only recorded read.
fn overflowing_boxes(
    home: &Home<Shop>,
    reader: &Session<Shop>,
    runs: &std::cell::Cell<u64>,
) -> u64 {
    let diag = home.diagnostics();
    home.save::<Measure>(
        &reader.pin().unwrap(),
        Reading::for_rows(b"empty boxes", &[]).with_queries(),
        |r, _| {
            runs.set(runs.get() + 1);
            let before = diag.reading_stats().read_units;
            let mut hits = 0;
            for i in 0..65537 {
                let x = f64::from(i);
                let area = SpatialBox::new([x, 0., 0.], [x, 1., 1.]).unwrap();
                hits += r.probe::<Areas>(&IndexProbe::overlapping(area)?)?.len() as u64;
            }
            assert_eq!(diag.reading_stats().read_units, before + 1);
            Ok(hits)
        },
    )
    .unwrap()
}

#[test]
fn empty_spatial_probes_release_operands_and_track_an_insert() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "reader", EDITOR);
    let runs = std::cell::Cell::new(0);
    assert_eq!(
        overflowing_boxes(&home, &home.session(who).unwrap(), &runs),
        0
    );
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let writer = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let reader = home.session(who).unwrap();
    let writes = home.media_counters().writes;
    assert_eq!(
        reader
            .pin()
            .unwrap()
            .ask_once::<Measure>(
                Reading::for_rows(b"empty boxes", &[]).with_queries(),
                |_, _| panic!("coarse index should survive")
            )
            .unwrap(),
        0
    );
    assert_eq!(home.media_counters().writes, writes);
    assert_eq!(home.diagnostics().reading_stats().read_units, 1);
    let read = || overflowing_boxes(&home, &reader, &runs);
    edit(&writer, |d| d.insert(solid(1., 1)));
    assert_eq!((read(), read(), runs.get()), (1, 1, 2));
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
    let runs = std::cell::Cell::new(0);
    let read = || overflowing_boxes(&home, &reader, &runs);
    assert_eq!((read(), read(), runs.get()), (1, 1, 1));
    assert_eq!(home.diagnostics().reading_stats().read_units, 1);
    edit(&writer, |d| d.move_scope(id, private));
    assert_eq!((read(), read(), runs.get()), (0, 0, 2));
}
