use crate::suite::one_job::PersistOnce;
#[test]
fn unrelated_commits_do_not_run_the_producer() {
    let (home, editor) = super::editor_home();
    let ids = super::parts(&editor, 2);
    let read = || super::readings(&home, &editor.pin().unwrap(), &ids[..1]);
    assert_eq!(read(), [(0, super::Memo::Produced)]);
    let diagnostics = home.diagnostics();
    for x in 2..=1001 {
        editor
            .act::<super::Edit, _>(super::Run::Fresh, editor.principal(), None, |w| {
                w.set(ids[1], super::Part::X, x)
            })
            .and_then(super::Acted::executed)
            .unwrap();
        let before = diagnostics.reading_stats();
        assert_eq!(read(), [(0, super::Memo::Reused)]);
        assert_eq!(diagnostics.reading_stats().compared - before.compared, 0);
    }
}

#[test]
fn a_second_crossing_survives_restoring_the_first_and_reading_an_old_pin() {
    use super::*;
    let (home, editor) = editor_home();
    let ids = parts(&editor, 2);
    let rows = [ids[0].id(), ids[1].id()];
    let read = |pin: &PinnedSnapshot<Cad>| {
        observed(&home, || {
            pin.ask_once::<PartCount>(Reading::for_rows(b"sum", &rows), |c, _| {
                Ok((c.view(ids[0])?.x + c.view(ids[1])?.x) as u64)
            })
            .unwrap()
        })
    };
    let set = |i: usize, x| {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(ids[i], Part::X, x)
            })
            .and_then(Acted::executed)
            .unwrap()
    };
    let first = editor.pin().unwrap();
    assert_eq!(read(&first), (1, Memo::Produced));
    use crate::suite::lean_vectors::{definition, numbers};
    let lean =
        include_str!("../../../../../proofs/lean/composition/relational_signal/ReadingMarks.lean");
    let script = numbers(definition(lean, "crossingVector"));
    set(script[0] as usize, 3);
    let middle = editor.pin().unwrap();
    set(script[1] as usize, 0);
    let restored = editor.pin().unwrap();
    set(script[2] as usize, 9);
    assert_eq!(read(&restored), (1, Memo::Reused));
    assert_eq!(read(&first), (1, Memo::Reused));
    assert_eq!(read(&editor.pin().unwrap()), (9, Memo::Produced));
    assert_eq!(read(&middle).0, 4);
    assert_eq!(read(&editor.pin().unwrap()), (9, Memo::Reused));
}

#[test]
fn the_fork_compares_the_parent_once_and_then_tracks_its_own_edits() {
    use super::*;
    let (home, editor) = editor_home();
    let ids = parts(&editor, 1);
    let main = editor.pin().unwrap();
    assert_eq!(readings(&home, &main, &ids), [(0, Memo::Produced)]);
    let branch = editor.branches().create("draft").unwrap();
    editor.branches().switch(branch).unwrap();
    let read = || readings(&home, &editor.pin().unwrap(), &ids);
    let diag = home.diagnostics();
    let before = diag.reading_stats();
    assert_eq!(read(), [(0, Memo::Reused)]);
    assert_eq!(read(), [(0, Memo::Reused)]);
    assert_eq!(diag.reading_stats().compared - before.compared, 1);
    assert_eq!(diag.reading_stats().nodes, 2);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(ids[0], Part::X, 7)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(read(), [(7, Memo::Produced)]);
    assert_eq!(readings(&home, &main, &ids), [(0, Memo::Reused)]);
}

#[test]
fn eight_disjoint_versions_keep_their_pins_and_the_ninth_retires_the_oldest() {
    use super::*;
    let (home, editor) = editor_home();
    let ids = parts(&editor, 1);
    let first = editor.pin().unwrap();
    let diag = home.diagnostics();
    assert_eq!(readings(&home, &first, &ids), [(0, Memo::Produced)]);
    for n in 1..=8 {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(ids[0], Part::X, n)
            })
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(
            readings(&home, &editor.pin().unwrap(), &ids),
            [(n as u64, Memo::Produced)]
        );
        assert_eq!(diag.reading_stats().nodes, 8.min(n as usize + 1));
        if n == 7 {
            assert_eq!(readings(&home, &first, &ids), [(0, Memo::Reused)]);
        }
    }
    assert_eq!(readings(&home, &first, &ids), [(0, Memo::Produced)]);
    assert_eq!(home.memo_stats().unwrap().resident, 8);
    assert_eq!(diag.reading_stats().read_units, 8);
}

#[test]
fn an_expired_position_still_hits_the_exact_basis() {
    use super::*;
    let (home, editor) = editor_home();
    let ids = parts(&editor, 2);
    let first = editor.pin().unwrap();
    let read = || readings(&home, &first, &ids[..1]);
    assert_eq!(read(), [(0, Memo::Produced)]);
    let diag = home.diagnostics();
    let mut second = None;
    for n in 1..=4097 {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(ids[1], Part::X, n + 1)
            })
            .and_then(Acted::executed)
            .unwrap();
        if n == 1 {
            second = Some(editor.pin().unwrap());
        }
        if n >= 4095 {
            let before = diag.reading_stats();
            assert_eq!(read(), [(0, Memo::Reused)]);
            assert_eq!(diag.reading_stats().compared - before.compared, 0);
            assert_eq!(
                readings(&home, second.as_ref().unwrap(), &ids[..1]),
                [(0, Memo::Reused)]
            );
            assert_eq!(
                diag.reading_stats().compared - before.compared,
                u64::from(n == 4097)
            );
        }
    }
}

#[test]
fn the_next_read_unit_evicts_a_resident_before_the_callback_runs() {
    use super::*;
    let (home, editor) = editor_home();
    let table = parts(&editor, 1)[0].id().table();
    let rows: Vec<_> = (10..65546)
        .map(|slot| worth_query_host::EntityId::new(table, slot, 0))
        .collect();
    let diag = home.diagnostics();
    let pin = editor.pin().unwrap();
    let run = |key: u8, rows: &[_]| {
        pin.ask_once::<PartCount>(Reading::for_rows(&[key], rows), |_, _| {
            assert!(diag.reading_stats().read_units <= 524288);
            Ok(u64::from(key))
        })
        .unwrap()
    };
    for key in 0..8 {
        assert_eq!(run(key, &rows), u64::from(key));
    }
    assert_eq!(diag.reading_stats().read_units, 524288);
    assert_eq!(home.memo_stats().unwrap().evictions, 0);
    assert_eq!(run(8, &rows[..1]), 8);
    assert_eq!(home.memo_stats().unwrap().evictions, 1);
    assert_eq!(diag.reading_stats().read_units, 524288 - 65536 + 1);
}

#[test]
fn the_next_branch_retires_the_least_recently_used_graph() {
    use super::*;
    let (home, editor) = editor_home();
    let diag = home.diagnostics();
    for n in 1..=257 {
        editor.branches().switch(worth_query_host::MAIN).unwrap();
        let branch = editor.branches().create(&format!("trial-{n}")).unwrap();
        editor.branches().switch(branch).unwrap();
        let pin = editor.pin().unwrap();
        let value =
            pin.ask_once::<PartCount>(Reading::self_contained_untracked(b"empty"), |_, _| Ok(1));
        assert_eq!(value.unwrap(), 1);
        if n >= 256 {
            assert_eq!(diag.reading_stats().nodes, 256);
            assert_eq!(home.memo_stats().unwrap().resident, 256);
        }
    }
}

#[test]
fn deleting_a_branch_and_evicting_its_only_value_are_order_independent() {
    use super::*;
    use worth_query_host::{Ability, RamDisk, RamMedia, MAIN};
    for order in ["drop first", "evict first", "concurrent"] {
        let budget = MemoBudget::entries(NonZeroUsize::MIN);
        let home = open_on(RamMedia::new(&RamDisk::new()), config().memo_budget(budget));
        let who = principal(&home, "owner", &[EDITOR, &[Ability::Delete]].concat());
        let editor = home.session(who).unwrap();
        let rows = parts(&editor, 1);
        let branch = editor.branches().create("scratch").unwrap();
        editor.branches().switch(branch).unwrap();
        assert_eq!(
            readings(&home, &editor.pin().unwrap(), &rows),
            [(0, Memo::Produced)]
        );
        editor.branches().switch(MAIN).unwrap();
        let other = home.session(who).unwrap();
        let remove = || editor.branches().delete("scratch").unwrap();
        let replace = || {
            let pin = other.pin().unwrap();
            pin.ask_once::<PartCount>(
                Reading::for_rows(b"replacement", &[rows[0].id()]),
                |_, _| Ok(9),
            )
            .unwrap()
        };
        match order {
            "drop first" => {
                remove();
                assert_eq!(replace(), 9);
            }
            "evict first" => {
                assert_eq!(replace(), 9);
                remove();
            }
            _ => std::thread::scope(|scope| {
                let dropped = scope.spawn(remove);
                assert_eq!(replace(), 9);
                dropped.join().unwrap();
            }),
        }
        let stats = home.diagnostics().reading_stats();
        assert_eq!(
            (
                stats.nodes,
                stats.staged,
                stats.read_units,
                stats.held_outside
            ),
            (1, 0, 1, 0)
        );
        assert_eq!(home.memo_stats().unwrap().resident, 1);
    }
}

#[test]
fn undo_and_redo_reuse_exact_bases_without_comparison() {
    use super::*;
    let (home, editor) = editor_home();
    let ids = parts(&editor, 1);
    let read = || readings(&home, &editor.pin().unwrap(), &ids);
    assert_eq!(read(), [(0, Memo::Produced)]);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(ids[0], Part::X, 7)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(read(), [(7, Memo::Produced)]);
    let diag = home.diagnostics();
    let before = diag.reading_stats();
    for _ in 0..3 {
        editor
            .history()
            .undo(&editor.branch_head().unwrap())
            .unwrap();
        assert_eq!(read(), [(0, Memo::Reused)]);
        editor
            .history()
            .redo(&editor.branch_head().unwrap())
            .unwrap();
        assert_eq!(read(), [(7, Memo::Reused)]);
    }
    assert_eq!(diag.reading_stats().compared, before.compared);
}

#[test]
fn alternating_untracked_pins_hit_both_variants() {
    use super::*;
    let (home, editor) = editor_home();
    let ids = parts(&editor, 1);
    let pins: Vec<_> = (1..=2)
        .map(|x| {
            let pin = editor.pin().unwrap();
            editor
                .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                    w.set(ids[0], Part::X, x)
                })
                .and_then(Acted::executed)
                .unwrap();
            pin
        })
        .collect();
    for pass in 0..4 {
        for (i, pin) in pins.iter().enumerate() {
            assert_eq!(
                readings(&home, pin, &ids),
                [(
                    i as u64,
                    if pass == 0 {
                        Memo::Produced
                    } else {
                        Memo::Reused
                    }
                )]
            );
        }
    }
}

#[test]
fn fork_vector_compares_each_branches_own_disclosure() {
    use super::*;
    use crate::suite::{
        fixture::grant,
        lean_vectors::{definition, numbers},
    };
    use worth_query_host::{Ability, Grant, GrantTarget, Rights, MAIN};
    let lean = include_str!("../../../../../proofs/lean/HostSoundness/ReadingDisclosure.lean");
    let vector = numbers(definition(lean, "forkVector"));
    assert_eq!(vector.len(), 8);
    for &[parent, forked] in vector.as_chunks::<2>().0 {
        let (home, editor) = editor_home();
        let id = parts(&editor, 1)[0];
        let reader = principal(&home, "reader", &[Ability::Read]);
        let fork = editor.branches().create("draft").unwrap();
        grant(
            &home,
            ("reader@draft", reader),
            &[Ability::Read],
            GrantTarget::Branch(fork),
        );
        for (branch, allowed, name) in [(MAIN, parent, "deny-main"), (fork, forked, "deny-draft")] {
            if allowed == 0 {
                let g = home.governance();
                g.grant(&Grant::deny(
                    g.grant_id(name.as_bytes()),
                    reader,
                    Rights::of(&[Ability::Read]),
                    GrantTarget::Branch(branch),
                ))
                .unwrap();
            }
        }
        let session = home.session(reader).unwrap();
        let read = |branch| {
            let pin = session.pin_branch(branch).unwrap();
            observed(&home, || {
                pin.ask_once::<PartCount>(Reading::for_rows(b"visible", &[id.id()]), |r, _| {
                    Ok(u64::from(r.exists(id)?))
                })
                .unwrap()
            })
        };
        assert_eq!(read(MAIN), (parent, Memo::Produced));
        let expected = if parent == forked {
            Memo::Reused
        } else {
            Memo::Produced
        };
        let diag = home.diagnostics();
        let before = diag.reading_stats().compared;
        assert_eq!(
            read(fork),
            (forked, expected),
            "parent {parent}, fork {forked}"
        );
        assert_eq!(diag.reading_stats().compared - before, 1);
        assert_eq!(read(fork), (forked, Memo::Reused));
    }
}

#[test]
fn nine_full_readings_fit_a_larger_budget_and_the_last_survives_reopen() {
    use super::*;
    use worth_query_host::{RamDisk, RamMedia};
    let disk = RamDisk::new();
    let max = worth_relational::MAX_READING_UNITS;
    assert!(MemoBudget::default().reading_units(max + 1).is_none());
    let budget = MemoBudget::default()
        .resident_units(9 * max)
        .reading_units(max)
        .unwrap();
    let home = open_on(RamMedia::new(&disk), config().memo_budget(budget));
    let actor = principal(&home, "editor", EDITOR);
    let editor = home.session(actor).unwrap();
    let table = parts(&editor, 1)[0].id().table();
    let rows: Vec<_> = (10..65546)
        .map(|slot| worth_query_host::EntityId::new(table, slot, 0))
        .collect();
    let pin = editor.pin().unwrap();
    for key in 0..8 {
        pin.ask_once::<PartCount>(Reading::for_rows(&[key], &rows), |_, _| Ok(u64::from(key)))
            .unwrap();
    }
    let last = Reading::for_rows(b"last", &rows);
    home.save::<PartCount>(&pin, last, |_, _| Ok(8)).unwrap();
    assert_eq!(home.diagnostics().reading_stats().read_units, 9 * max);
    assert_eq!(home.memo_stats().unwrap().evictions, 0);
    drop((pin, editor));
    home.close().unwrap();
    drop(home);

    // A narrower admission setting cannot redefine the durable format.
    let narrow = budget.reading_units(max - 1).unwrap();
    let home = open_on(RamMedia::new(&disk), config().memo_budget(narrow));
    let pin = home.session(actor).unwrap().pin().unwrap();
    assert_eq!(
        home.save::<PartCount>(&pin, last, |_, _| panic!("lost durable answer"))
            .unwrap(),
        8
    );
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    let other = Reading::for_rows(b"other", &rows);
    for value in [9, 10] {
        assert_eq!(
            home.save::<PartCount>(&pin, other, |_, _| Ok(value))
                .unwrap(),
            value
        );
    }
    assert_eq!(home.diagnostics().reading_stats().read_units, 0);
}

#[test]
fn one_graph_and_one_position_force_comparison_then_branch_eviction() {
    use super::*;
    use worth_query_host::{RamDisk, RamMedia};
    let budget = MemoBudget::default().graph_retention(NonZeroUsize::MIN, NonZeroUsize::MIN);
    let home = open_on(RamMedia::new(&RamDisk::new()), config().memo_budget(budget));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ids = parts(&editor, 2);
    let first = editor.pin().unwrap();
    assert_eq!(readings(&home, &first, &ids[..1]), [(0, Memo::Produced)]);
    let change = |n| {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(ids[1], Part::X, n)
            })
            .and_then(Acted::executed)
            .unwrap()
    };
    change(3);
    let old = editor.pin().unwrap();
    change(4);
    let diag = home.diagnostics();
    let before = diag.reading_stats().compared;
    assert_eq!(readings(&home, &old, &ids[..1]), [(0, Memo::Reused)]);
    assert_eq!(diag.reading_stats().compared - before, 1);
    let branch = editor.branches().create("draft").unwrap();
    let fork = editor.pin_branch(branch).unwrap();
    assert_eq!(readings(&home, &fork, &ids[..1]), [(0, Memo::Produced)]);
    assert_eq!(diag.reading_stats().nodes, 1);
}

#[test]
fn reopening_with_a_different_implicit_page_size_recomputes_a_persisted_query() {
    use super::*;
    use crate::suite::fixture::Costly;
    use worth_query_host::{QueryPolicy, RamDisk, RamMedia};
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let actor = principal(&home, "editor", EDITOR);
    parts(&home.session(actor).unwrap(), 3);
    let read = |home: &Home<Cad>| {
        let pin = home.session(actor).unwrap().pin().unwrap();
        home.save::<PartCount>(
            &pin,
            Reading::for_rows(b"page", &[]).with_queries(),
            |reader, _| Ok(reader.query(Costly { at_least: 0 })?.rows().len() as u64),
        )
        .unwrap()
    };
    assert_eq!(read(&home), 3);
    home.close().unwrap();
    drop(home);
    let policy = QueryPolicy {
        default_page_size: std::num::NonZeroU32::MIN,
        ..Default::default()
    };
    let home = open_on(RamMedia::new(&disk), config().query_policy(policy));
    assert_eq!(read(&home), 1);
}
