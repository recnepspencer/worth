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
    let ids: Vec<_> = hidden.iter().map(|id| id.id()).collect();
    let read = || {
        reader
            .pin()
            .unwrap()
            .produce::<Measure>(Reading::for_rows(b"hidden", &ids), |r| {
                let mut count = 0;
                for id in &hidden {
                    count += u64::from(r.exists(*id)?);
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
        pin.produce::<Measure>(Reading::for_rows(b"one", &[id.id()]), |r| {
            Ok(u64::from(r.exists(id)?))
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
            .produce::<Measure>(Reading::for_rows(b"access", &[id.id()]), |r| {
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
            .produce::<Measure>(Reading::for_rows(b"area", &[]).with_queries(), probe)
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
