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
            pin.produce::<PartCount>(Reading::for_rows(b"sum", &rows), |c| {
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
    for n in 1..=4096 {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(ids[1], Part::X, n + 1)
            })
            .and_then(Acted::executed)
            .unwrap();
        if n >= 4095 {
            let before = diag.reading_stats();
            assert_eq!(read(), [(0, Memo::Reused)]);
            assert_eq!(diag.reading_stats().compared - before.compared, 0);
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
        pin.produce::<PartCount>(Reading::for_rows(&[key], rows), |_| {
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
            pin.produce::<PartCount>(Reading::self_contained_untracked(b"empty"), |_| Ok(1));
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
            pin.produce::<PartCount>(Reading::for_rows(b"replacement", &[rows[0].id()]), |_| {
                Ok(9)
            })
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
        editor.history().undo().unwrap();
        assert_eq!(read(), [(0, Memo::Reused)]);
        editor.history().redo().unwrap();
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
