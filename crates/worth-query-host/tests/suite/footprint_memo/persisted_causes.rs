use super::*;
use worth_query_host::{CausalBudget, RamDisk, RamMedia};

const BUDGET: CausalBudget = CausalBudget {
    max_depth: 3,
    max_nodes: 10,
};

#[test]
fn persisted_causes_survive_reopen_without_execution() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let ids = parts(&editor, 4);
    let (source, mid, end, far) = (ids[0], ids[1], ids[2], ids[3]);
    let authored = editor.pin().unwrap().commit();
    editor
        .act::<Edit, _>(Run::Fresh, who, None, |w| w.set(far, Part::Y, 12))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    assert_ne!(authored, pin.commit());
    home.produce_persisted::<PartCount>(
        &pin,
        Reading::for_rows(b"end", &[]).publishes(end, Part::Y),
        |outer| {
            outer.produce::<PartCount, _, _>(
                Reading::for_rows(b"mid", &[source.id()]).publishes(mid, Part::Y),
                |inner| Ok(inner.field(source, Part::X)?.present().unwrap() as u64),
            )
        },
    )
    .unwrap();
    let inspect = |pin: &PinnedSnapshot<Cad>| {
        let forward = pin.impact(source, Part::X, BUDGET).unwrap();
        let back = pin.why_derived(end, Part::Y, BUDGET).unwrap();
        assert_eq!(
            forward.derived,
            [(mid.id(), Part::Y.id()), (end.id(), Part::Y.id())]
        );
        assert!(!forward.truncated);
        let short = pin
            .impact(
                source,
                Part::X,
                CausalBudget {
                    max_depth: 1,
                    ..BUDGET
                },
            )
            .unwrap();
        assert_eq!(short.derived, [(mid.id(), Part::Y.id())]);
        assert!(short.truncated);
        assert!(pin.impact(far, Part::X, BUDGET).unwrap().derived.is_empty());
        assert!(pin
            .impact(source, Part::Y, BUDGET)
            .unwrap()
            .derived
            .is_empty());
        let tree = back.unwrap();
        let middle = (mid.id(), Part::Y.id());
        let input = (source.id(), Part::X.id());
        assert_eq!(
            tree.edges,
            [((end.id(), Part::Y.id()), middle), (middle, input)]
        );
        assert_eq!(tree.commits, [(input, authored)]);
        (forward, tree)
    };
    let before = inspect(&pin);
    drop((pin, editor));
    home.close().unwrap();
    drop(home);
    let home = open_on(RamMedia::new(&disk), config());
    let pin = home.session(who).unwrap().pin().unwrap();
    let start = home.reading_stats::<PartCount>(&pin, None).unwrap();
    assert_eq!(inspect(&pin), before);
    assert_eq!(
        home.reading_stats::<PartCount>(&pin, None)
            .unwrap()
            .since(start)
            .executions,
        0
    );
}

#[test]
fn persisted_causes_hide_supplier_inaccessible_subjects_inputs_and_cutoffs() {
    use crate::suite::fixture::{entrant, grant, VIEWER};
    use worth_query_host::GrantTarget;
    let world = |hidden: bool| {
        let (home, editor) = editor_home();
        let supplier = entrant(&home, "supplier");
        let ids = parts(&editor, 3);
        let (source, shown, secret) = (ids[0], ids[1], ids[2]);
        for (name, id) in [("input", source), ("output", shown)] {
            grant(
                &home,
                (name, supplier),
                VIEWER,
                GrantTarget::Entity(id.id()),
            );
        }
        let pin = home.session(supplier).unwrap().pin().unwrap();
        let rows = [source.id(), secret.id()];
        home.produce_persisted::<PartCount>(
            &pin,
            Reading::for_rows(b"visible", &rows).publishes(shown, Part::Y),
            |r| {
                let value = r.field(source, Part::X)?.present().unwrap();
                if hidden {
                    assert!(r.field(secret, Part::X)?.present().is_none());
                    assert!(r.field(source, Part::COST)?.present().is_none());
                }
                Ok(value as u64)
            },
        )
        .unwrap();
        if hidden {
            for reading in [
                Reading::for_rows(b"hidden row", &rows).publishes(secret, Part::Y),
                Reading::for_rows(b"hidden field", &rows).publishes(shown, Part::COST),
            ] {
                home.produce_persisted::<PartCount>(&pin, reading, |r| {
                    Ok(r.field(source, Part::X)?.present().unwrap() as u64)
                })
                .unwrap();
            }
            home.produce_persisted::<PartCount>(
                &editor.pin().unwrap(),
                Reading::for_rows(b"other audience", &rows).publishes(shown, Part::X),
                |r| Ok(r.field(source, Part::X)?.present().unwrap() as u64),
            )
            .unwrap();
        }
        let one = CausalBudget {
            max_nodes: 1,
            ..BUDGET
        };
        let forward = pin.impact(source, Part::X, one).unwrap();
        assert_eq!(
            pin.impact_many(
                &[(source.id(), Part::X.id()), (secret.id(), Part::X.id())],
                one
            )
            .unwrap(),
            [forward.clone(), pin.impact(secret, Part::X, one).unwrap()]
        );
        let back = pin.why_derived(shown, Part::Y, one).unwrap().unwrap();
        assert_eq!(forward.derived, [(shown.id(), Part::Y.id())]);
        assert!(!forward.truncated && !back.truncated);
        assert_eq!(back.edges, [(back.root, (source.id(), Part::X.id()))]);
        assert!(back.commits.is_empty(), "no branch account access");
        assert!(pin.why_derived(shown, Part::COST, one).unwrap().is_none());
        assert!(pin.why_derived(secret, Part::Y, one).unwrap().is_none());
        assert!(pin.impact(secret, Part::X, one).unwrap().derived.is_empty());
        (forward, back)
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn causal_stored_reads_do_not_consume_memos_named_for_the_same_field() {
    let (home, s) = editor_home();
    let ids = parts(&s, 2);
    let (p, q) = (ids[0], ids[1]);
    let pin = s.pin().unwrap();
    home.produce_persisted::<PartCount>(
        &pin,
        Reading::for_rows(b"a", &[p.id()]).publishes(p, Part::Y),
        |r| Ok(r.view(p)?.x as u64),
    )
    .unwrap();
    home.produce_persisted::<PartCount>(
        &pin,
        Reading::for_rows(b"b", &[q.id()]).publishes(p, Part::X),
        |r| Ok(r.field(q, Part::X)?.present().unwrap() as u64),
    )
    .unwrap();
    assert_eq!(
        pin.impact(q, Part::X, BUDGET).unwrap().derived,
        [(p.id(), Part::X.id())]
    );
    assert!(pin.impact(p, Part::Y, BUDGET).unwrap().derived.is_empty());
    let tree = pin.why_derived(p, Part::Y, BUDGET).unwrap().unwrap();
    assert!(tree.edges.iter().all(|(_, input)| input.0 == p.id()));
    assert!(tree
        .commits
        .contains(&((p.id(), Part::X.id()), pin.commit())));
}

#[test]
fn a_resident_answer_is_charged_for_the_inputs_it_can_explain() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 4);
    let rows: Vec<_> = ids.iter().map(|id| id.id()).collect();
    let pin = editor.pin().unwrap();
    let charged = |reading: Reading<'_>| {
        let before = home.diagnostics().reading_stats().read_units;
        pin.produce::<PartCount>(reading, |r| {
            for id in &ids {
                r.field(*id, Part::X)?;
            }
            Ok(4)
        })
        .unwrap();
        home.diagnostics().reading_stats().read_units - before
    };
    let unnamed = charged(Reading::for_rows(b"unnamed", &rows));
    let named = charged(Reading::for_rows(b"named", &rows).publishes(ids[0], Part::Y));
    // Four inputs, two to a unit.
    assert_eq!(named, unnamed + 2);
}

#[test]
fn a_saved_answer_explains_only_while_its_own_rows_stand() {
    let (home, editor) = editor_home();
    let who = principal(&home, "editor", EDITOR);
    let ids = parts(&editor, 3);
    let (source, shown, far) = (ids[0], ids[1], ids[2]);
    let pin = editor.pin().unwrap();
    home.produce_persisted::<PartCount>(
        &pin,
        Reading::for_rows(b"shown", &[source.id()]).publishes(shown, Part::Y),
        |r| Ok(r.field(source, Part::X)?.present().unwrap() as u64),
    )
    .unwrap();
    let derived = |pin: &PinnedSnapshot<Cad>| pin.impact(source, Part::X, BUDGET).unwrap().derived;
    let set = |id, x| {
        editor
            .act::<Edit, _>(Run::Fresh, who, None, |w| w.set(id, Part::X, x))
            .and_then(Acted::executed)
            .unwrap();
        editor.pin().unwrap()
    };
    let named = [(shown.id(), Part::Y.id())];
    assert_eq!(derived(&pin), named);
    assert_eq!(derived(&set(far, 70)), named);
    assert!(derived(&set(source, 71)).is_empty());
    assert_eq!(derived(&pin), named);
}

#[test]
fn batched_impact_visits_only_matching_postings_once_in_request_order() {
    let (home, s) = editor_home();
    let ids = parts(&s, 66);
    let pin = s.pin().unwrap();
    for pair in ids.as_chunks::<2>().0 {
        home.produce_persisted::<PartCount>(
            &pin,
            Reading::for_rows(b"edge", &[pair[0].id()]).publishes(pair[1], Part::Y),
            |r| Ok(r.field(pair[0], Part::X)?.present().unwrap() as u64),
        )
        .unwrap();
    }
    let visits = || home.diagnostics().reading_stats().causal_memos;
    let seeds = [64, 0, 1, 64];
    let start = visits();
    let reports = pin
        .impact_many(&seeds.map(|i| (ids[i].id(), Part::X.id())), BUDGET)
        .unwrap();
    assert_eq!(visits() - start, 2);
    assert_eq!(reports[0].derived, [(ids[65].id(), Part::Y.id())]);
    assert!(reports[2].derived.is_empty());
    for (i, report) in seeds.into_iter().zip(reports) {
        assert_eq!(report, pin.impact(ids[i], Part::X, BUDGET).unwrap());
    }
    let start = visits();
    assert!(pin.why_derived(ids[1], Part::Y, BUDGET).unwrap().is_some());
    assert_eq!(visits() - start, 1);
}
