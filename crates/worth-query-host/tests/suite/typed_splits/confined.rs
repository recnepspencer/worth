use super::*;
use worth_query_host::{CausalBudget, Confined, PinnedSnapshot, Reading};

const BUDGET: CausalBudget = CausalBudget {
    max_depth: 3,
    max_nodes: 10,
};

fn inspect(pin: &PinnedSnapshot<Lots>, root: Row, shown: Row, hidden: Row) {
    let source = (shown.id(), Parcel::AREA.id());
    let out = (root.id(), Parcel::AREA.id());
    assert_eq!(
        pin.impact(shown, Parcel::AREA, BUDGET).unwrap().derived,
        [out]
    );
    assert!(pin
        .impact(hidden, Parcel::AREA, BUDGET)
        .unwrap()
        .derived
        .is_empty());
    let tree = pin
        .why_derived(root, Parcel::AREA, BUDGET)
        .unwrap()
        .unwrap();
    assert_eq!(tree.edges, [(out, source)]);
    assert!(!tree.truncated);
}

#[test]
fn withheld_successor_is_absent_from_results_and_persisted_causes_even_after_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, parent, [root, shown, hidden]) = setup(&home);
    let reader = principal(&home, "supplier", VIEWER);
    let secret = ScopeKey::__from_raw_storage(3);
    grant(
        &home,
        ("private", s.principal()),
        EDITOR,
        GrantTarget::Scope(secret),
    );
    edit(&s, |w| w.move_scope(hidden, secret)).unwrap();
    let children = split(&s, parent, shown, hidden, false);
    let key = parent.id().to_bytes();
    let reading = Reading::for_rows(&key, &[])
        .with_dynamic_reads()
        .publishes(root, Parcel::AREA);
    let pin = home.session(reader).unwrap().pin().unwrap();
    pin.produce::<Locate>(Reading::whole_tables(b"visibility"), |r| {
        assert_eq!(
            r.resolve_name(parent, NameSelection::Exact)?,
            ResolvedName::Ambiguous {
                candidates: vec![shown.id()]
            }
        );
        assert_eq!(
            r.resolve_name(parent, NameSelection::AllDescendants)?,
            ResolvedName::Exact(shown.id())
        );
        let refusal = r
            .resolve_name(children[1], NameSelection::Exact)
            .unwrap_err();
        assert!(matches!(refusal, Error::Relational(e)
            if matches!(*e, worth_relational::Error::UnknownName(id) if id == children[1].id())));
        assert_eq!(r.name_of(hidden.id())?, None);
        Ok(1)
    })
    .unwrap();
    let count =
        |r: &Confined<'_, Lots>| match r.resolve_name(parent, NameSelection::AllDescendants)? {
            ResolvedName::Exact(id) => {
                assert_eq!(id, shown.id());
                Ok(1)
            }
            ResolvedName::Plural(ids) => {
                assert!(ids.contains(&hidden.id()));
                Ok(ids.len() as u64)
            }
            ResolvedName::Retired { .. } | ResolvedName::Ambiguous { .. } => {
                panic!("expected disclosed descendants")
            }
        };
    assert_eq!(
        home.produce_persisted::<Locate>(&pin, reading, count)
            .unwrap(),
        1
    );
    inspect(&pin, root, shown, hidden);
    let owner = s.principal();
    drop((pin, s));
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let start = home.reading_stats::<Locate>(&pin, None).unwrap();
    inspect(&pin, root, shown, hidden);
    assert_eq!(
        home.produce_persisted::<Locate>(&pin, reading, |_| panic!("cold hit"))
            .unwrap(),
        1
    );
    assert_eq!(
        home.reading_stats::<Locate>(&pin, None)
            .unwrap()
            .since(start)
            .executions,
        0
    );

    // Disclosure changes without a naming write. The old causal edge
    // must expire before a replacement answer is computed.
    let editor = home.session(owner).unwrap();
    edit(&editor, |w| w.move_scope(hidden, ScopeKey::DEFAULT)).unwrap();
    let pin = home.session(reader).unwrap().pin().unwrap();
    assert!(pin
        .impact(shown, Parcel::AREA, BUDGET)
        .unwrap()
        .derived
        .is_empty());
    assert_eq!(
        home.produce_persisted::<Locate>(&pin, reading, count)
            .unwrap(),
        2
    );
}

#[test]
fn resolving_discovered_holders_requires_a_dynamic_or_whole_table_reading() {
    let home = open(&RamDisk::new());
    let (s, name, _) = setup(&home);
    let pin = s.pin().unwrap();
    let result = pin.produce::<Locate>(Reading::self_contained_untracked(b""), |r| {
        r.resolve_name(name, NameSelection::Exact)?;
        Ok(1)
    });
    assert!(matches!(result, Err(Error::OutsideFootprint { .. })));
}

#[test]
fn a_cached_absent_holder_lookup_observes_a_birth_without_a_row_edit() {
    let home = open(&RamDisk::new());
    let (s, _, [_, row, _]) = setup(&home);
    let key = row.id().to_le_bytes();
    let lookup = || {
        s.pin()
            .unwrap()
            .produce::<Locate>(Reading::for_rows(&key, &[]).with_dynamic_reads(), |r| {
                Ok(u64::from(r.name_of(row.id())?.is_some()))
            })
            .unwrap()
    };
    assert_eq!(lookup(), 0);
    edit(&s, |w| w.name_entity(row, "lot.names", b"new")).unwrap();
    assert_eq!(lookup(), 1);
}

#[test]
fn withheld_sibling_edits_preserve_supplier_name_memo_and_causality() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, shown, hidden]) = setup(&home);
    let supplier = home.session(principal(&home, "supplier", VIEWER)).unwrap();
    let a = ScopeKey::__from_raw_storage(3);
    let b = ScopeKey::__from_raw_storage(4);
    for (label, scope) in [("first", a), ("second", b)] {
        grant(
            &home,
            (label, s.principal()),
            EDITOR,
            GrantTarget::Scope(scope),
        );
    }
    edit(&s, |w| w.move_scope(hidden, a)).unwrap();
    let children = split(&s, parent, shown, hidden, false);
    let key = parent.id().to_bytes();
    let reading = Reading::for_rows(&key, &[])
        .with_dynamic_reads()
        .publishes(root, Parcel::AREA);
    // A resident-only recipe cannot fall back to a durable answer.
    let resident = Reading::for_rows(b"resident", &[]).with_dynamic_reads();
    supplier
        .pin()
        .unwrap()
        .produce::<Locate>(resident, |r| {
            assert_eq!(
                r.resolve_name(parent, NameSelection::AllDescendants)?,
                ResolvedName::Exact(shown.id())
            );
            Ok(1)
        })
        .unwrap();
    let observe = || {
        let pin = supplier.pin().unwrap();
        let before = home.reading_stats::<Locate>(&pin, None).unwrap();
        assert_eq!(
            pin.produce::<Locate>(resident, |_| panic!("resident hit"))
                .unwrap(),
            1
        );
        let impact = pin.impact(shown, Parcel::AREA, BUDGET).unwrap();
        let why = pin.why_derived(root, Parcel::AREA, BUDGET).unwrap();
        let answer = home
            .produce_persisted::<Locate>(&pin, reading, |r| {
                assert_eq!(r.name_of(hidden.id())?, None);
                assert_eq!(
                    r.resolve_side::<Names, _>(parent, Role::Side, &ordinal(HIGH))?,
                    ResolvedName::Ambiguous {
                        candidates: vec![shown.id()]
                    }
                );
                assert_eq!(
                    r.resolve_name(parent, NameSelection::AllDescendants)?,
                    ResolvedName::Exact(shown.id())
                );
                Ok(1)
            })
            .unwrap();
        let runs = home
            .reading_stats::<Locate>(&pin, None)
            .unwrap()
            .since(before)
            .executions;
        (answer, runs, impact, why)
    };
    assert_eq!(observe().1, 1);
    let baseline = observe();
    assert_eq!((baseline.0, baseline.1), (1, 0));
    inspect(&supplier.pin().unwrap(), root, shown, hidden);
    edit(&s, |w| w.move_scope(hidden, b)).unwrap();
    let moved = observe();
    let (x, y) = edit(&s, |w| {
        w.in_scope(b);
        Ok((w.insert(Parcel { area: 5 })?, w.insert(Parcel { area: 6 })?))
    })
    .unwrap();
    split(&s, children[1], x, y, false);
    let divided = observe();
    assert_eq!([moved, divided], [baseline.clone(), baseline]);
}

#[test]
fn a_negative_stored_lookup_survives_private_split_retirement_and_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, name, [root, a, b]) = setup(&home);
    let reader = principal(&home, "supplier", VIEWER);
    let secret = ScopeKey::__from_raw_storage(3);
    grant(
        &home,
        ("private", s.principal()),
        EDITOR,
        GrantTarget::Scope(secret),
    );
    edit(&s, |w| {
        for row in [root, a, b] {
            w.move_scope(row, secret)?;
        }
        Ok(())
    })
    .unwrap();
    let key = name.id().to_bytes();
    let reading = Reading::for_rows(&key, &[]).with_dynamic_reads();
    let pin = home.session(reader).unwrap().pin().unwrap();
    let confined = pin.produce::<Locate>(Reading::self_contained_untracked(&key), |r| {
        r.resolve_stored_name(key, NameSelection::AllDescendants)?;
        Ok(1)
    });
    assert!(matches!(confined, Err(Error::OutsideFootprint { .. })));
    let result = home
        .produce_persisted::<Locate>(&pin, reading, |r| {
            let refusal = r
                .resolve_stored_name(key, NameSelection::AllDescendants)
                .unwrap_err();
            assert!(matches!(refusal, Error::Relational(e)
            if matches!(*e, worth_relational::Error::UnknownName(id) if id.to_bytes() == key)));
            Ok(0)
        })
        .unwrap();
    assert_eq!(result, 0);
    drop(pin);
    split(&s, name, a, b, false);
    edit(&s, |w| {
        w.delete(a)?;
        w.delete(b)
    })
    .unwrap();
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(reader).unwrap().pin().unwrap();
    assert_eq!(
        home.produce_persisted::<Locate>(&pin, reading, |_| panic!(
            "private changes woke the reader"
        ))
        .unwrap(),
        0
    );
    grant(
        &home,
        ("disclose", reader),
        VIEWER,
        GrantTarget::Scope(secret),
    );
    let pin = home.session(reader).unwrap().pin().unwrap();
    assert_eq!(
        home.produce_persisted::<Locate>(&pin, reading, |r| {
            assert!(matches!(
                r.resolve_stored_name(key, NameSelection::AllDescendants)?,
                ResolvedName::Retired { .. }
            ));
            Ok(1)
        })
        .unwrap(),
        1
    );
}

#[test]
fn live_frames_name_birth_wakes_a_cached_absence() {
    use crate::suite::live_frames::{install, offered, vector};
    let home = open(&RamDisk::new());
    let (s, _, [_, row, _]) = setup(&home);
    let mut d = s.live_display().unwrap();
    let lookup = |pin: &PinnedSnapshot<Lots>| {
        pin.produce::<Locate>(
            Reading::for_rows(&row.id().to_le_bytes(), &[row.id()]).with_dynamic_reads(),
            |r| {
                let Some(name) = r.name_of(row.id())? else {
                    return Ok(0);
                };
                assert_eq!(
                    r.resolve_name(name, NameSelection::Exact)?,
                    ResolvedName::Exact(row.id())
                );
                Ok(r.view(row)?.area as u64)
            },
        )
        .unwrap()
    };
    install(&mut d);
    let supplier = home
        .session(crate::suite::fixture::entrant(&home, "supplier"))
        .unwrap();
    let mut hidden = supplier.live_display().unwrap();
    install(&mut hidden);
    let before = lookup(d.shown().unwrap().pin());
    edit(&s, |w| w.name_entity(row, "lot.names", b"new")).unwrap();
    assert!(matches!(
        hidden.poll().unwrap(),
        worth_query_host::DisplayFrame::Quiet
    ));
    assert_eq!(
        [before, lookup(offered(&mut d).shown().pin())].as_slice(),
        vector("namesVector")
    );
}
