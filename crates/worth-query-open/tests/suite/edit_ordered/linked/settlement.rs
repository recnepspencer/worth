use super::*;
use std::sync::Mutex;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[test]
fn an_insert_into_an_empty_range_replaces_the_speculative_answer() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let calls = Mutex::new([0; 4]);
    let (root, _) = editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 0 })?;
            let root = d.insert_owned(book, entry(90))?;
            d.edit_ordered(
                &[0_usize, 1, 2, 3],
                |view, &item| {
                    calls.lock().unwrap()[item] += 1;
                    let answer = match item {
                        1 => view
                            .probe::<ByTag>(&IndexProbe::Range(Value::Int(6), Value::Int(8)))?
                            .len(),
                        2 => usize::from(view.neighbors::<Link>(root, 0)?.truncated()),
                        3 => view
                            .probe::<BySpan>(&IndexProbe::Stab(Value::Int(42)))?
                            .len(),
                        _ => 0,
                    };
                    Ok::<_, Error>((item, answer))
                },
                |stage, (item, n)| {
                    match item {
                        0 => {
                            let new = stage.insert_owned(book, entry(7))?;
                            stage.relate::<Link>(root, new)?;
                        }
                        1 => stage.set(root, Entry::NOTE, i64::try_from(n).unwrap())?,
                        2 => assert_eq!(n, 1),
                        _ => assert_eq!(n, 0),
                    }
                    Ok(())
                },
            )?;
            Ok(root)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        editor.pin().unwrap().view(root).unwrap().note,
        worth_query_decl::Disclosed::Present(1)
    );
    assert_eq!(calls.into_inner().unwrap(), [1, 2, 2, 1]);
}

#[test]
fn an_inserted_row_is_found_by_the_later_box_interval_and_key_that_missed_it() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let calls = Mutex::new([0; 5]);
    let mut found = Vec::new();
    editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 0 })?;
            d.edit_ordered(
                &[0_usize, 1, 2, 3, 4],
                |view, &item| {
                    calls.lock().unwrap()[item] += 1;
                    let hits = match item {
                        0 => return Ok(None),
                        1 => view.probe::<ByArea>(&IndexProbe::overlapping(area(7))?)?,
                        2 => view.probe::<BySpan>(&IndexProbe::Stab(Value::Int(8)))?,
                        3 => {
                            let keys = IndexProbe::Range(Value::Int(16), Value::Int(18));
                            view.probe::<ByTag>(&keys)?
                        }
                        _ => view.probe::<ByArea>(&IndexProbe::overlapping(area(8))?)?,
                    };
                    Ok::<_, Error>(Some(hits.len()))
                },
                |stage, answer| {
                    match answer {
                        Some(count) => found.push(count),
                        None => drop(stage.insert_owned(book, entry(7))?),
                    }
                    Ok(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(found, [1, 1, 1, 0]);
    assert_eq!(calls.into_inner().unwrap(), [1, 2, 2, 2, 1]);
}

#[test]
fn deleting_a_linked_row_keeps_the_basis_and_rechecks_the_candidate() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let ((root, leaf), _) = editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let root = d.insert_owned(book, entry(1))?;
            let leaf = d.insert_owned(book, entry(7))?;
            d.relate::<Link>(root, leaf)?;
            Ok((root, leaf))
        })
        .and_then(Acted::executed)
        .unwrap();
    let calls = Mutex::new([0; 4]);
    editor
        .act(Run::fresh(who, Change {}), |d, _| {
            d.edit_ordered(
                &[0_usize, 1, 2, 3],
                |view, &item| {
                    calls.lock().unwrap()[item] += 1;
                    let n = match item {
                        1 => view.neighbors::<Link>(root, 2)?.steps().len(),
                        2 => view
                            .probe::<ByArea>(&IndexProbe::overlapping(area(7))?)?
                            .len(),
                        3 => {
                            assert_eq!(
                                view.neighbors_before::<Link>(root, 1)?.steps()[0].1.id()?,
                                leaf
                            );
                            assert_eq!(
                                view.neighbors_in_before::<Link>(leaf, 1)?.steps()[0]
                                    .1
                                    .id()?,
                                root
                            );
                            0
                        }
                        _ => 0,
                    };
                    Ok::<_, Error>((item, n))
                },
                |s, (item, n)| {
                    if item == 0 {
                        s.delete(leaf)?;
                    }
                    assert_eq!(n, 0);
                    Ok(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(calls.into_inner().unwrap(), [1, 2, 2, 1]);
    assert!(!editor.pin().unwrap().exists(leaf).unwrap());
}

#[test]
fn caught_probe_refusal_fences_a_competing_phantom_and_discards_structural_writes() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let ((book, root, leaf), _) = editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let root = d.insert_owned(book, entry(0))?;
            let leaf = d.insert_owned(book, entry(1))?;
            d.relate::<Link>(root, leaf)?;
            Ok((book, root, leaf))
        })
        .and_then(Acted::executed)
        .unwrap();
    let mut answers = Vec::new();
    let (_, commit) = editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let refused = d.edit_ordered(
                &[false, true],
                |view, &probe| {
                    if probe
                        && view
                            .probe::<BySpan>(&IndexProbe::Stab(Value::Int(70)))?
                            .is_empty()
                    {
                        return Err(worth_query_host::Error::not_found_entity(root.id()));
                    }
                    Ok(probe)
                },
                |stage, probe| {
                    if !probe {
                        stage.unrelate::<Link>(root, leaf)?;
                        stage.delete(leaf)?;
                        stage.insert_owned(book, entry(25))?;
                    }
                    Ok(())
                },
            );
            match refused {
                Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound => {
                    answers.push(false)
                }
                Ok(()) => answers.push(true),
                Err(e) => return Err(e),
            }
            if answers.len() == 1 {
                assert_eq!(d.read_field(leaf, Entry::NUMBER)?, Some(1));
                home.session(who)?
                    .act(Run::fresh(who, Change {}), |other, _| {
                        other.insert_owned(book, entry(70))
                    })?
                    .executed()?;
            }
            d.set(root, Entry::END, 10)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(commit.attempts(), 2);
    assert_eq!(answers, [false, true]);
    assert!(!editor.pin().unwrap().exists(leaf).unwrap());
}

#[test]
fn a_matching_key_in_another_book_neither_appears_nor_invalidates() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "writer", EDITOR);
    let ((a, b, id), _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(who, Change {}), |d, _| {
            let a = d.insert(Book { label: 1 })?;
            let b = d.insert(Book { label: 2 })?;
            let id = d.insert_owned(a, entry(5))?;
            Ok((a, b, id))
        })
        .and_then(Acted::executed)
        .unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    let calls = Mutex::new(0);
    open(&disk)
        .session(who)
        .unwrap()
        .act(Run::fresh(who, Change {}), |d, _| {
            d.edit_ordered(
                &[false, true],
                |v, &read| {
                    if read {
                        *calls.lock().unwrap() += 1;
                        for found in [
                            v.probe_owned::<ByTag>(a, &IndexProbe::Exact(Value::Int(5)))?,
                            v.probe_owned::<BySpan>(a, &IndexProbe::Stab(Value::Int(6)))?,
                            v.probe_owned::<ByArea>(a, &IndexProbe::overlapping(area(5))?)?,
                        ] {
                            assert_eq!(found.len(), 1);
                            assert_eq!(found[0].id()?, id);
                        }
                    }
                    Ok::<_, Error>(read)
                },
                |s, read| {
                    if !read {
                        s.insert_owned(b, entry(5))?;
                    }
                    Ok(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(calls.into_inner().unwrap(), 1);
}

#[test]
fn a_move_within_one_grid_cell_invalidates_only_exact_overlap() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let calls = Mutex::new([0; 4]);
    let region = |x| SpatialBox::new([x, 0.1], [x + 0.1, 0.2]).unwrap();
    home.session(who)
        .unwrap()
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let mut record = entry(1);
            record.area = region(0.1);
            let id = d.insert_owned(book, record)?;
            d.edit_ordered(
                &[0_usize, 1, 2, 3],
                |v, &item| {
                    calls.lock().unwrap()[item] += 1;
                    let x = [0.0, 0.1, 0.4, 0.8][item];
                    let n = v
                        .probe_owned::<ByArea>(book, &IndexProbe::overlapping(region(x))?)?
                        .len();
                    Ok::<_, Error>((item, n))
                },
                |s, (item, n)| {
                    match item {
                        0 => s.set(id, Entry::AREA, region(0.4))?,
                        2 => assert_eq!(n, 1),
                        _ => assert_eq!(n, 0),
                    }
                    Ok(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(calls.into_inner().unwrap(), [1, 2, 2, 1]);
}

#[test]
fn removing_the_omitted_edge_changes_truncation_but_not_the_reverse_range() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let ((root, first, second), _) = editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let root = d.insert_owned(book, entry(0))?;
            let a = d.insert_owned(book, entry(1))?;
            let b = d.insert_owned(book, entry(2))?;
            d.relate::<Link>(root, a)?;
            d.relate::<Link>(root, b)?;
            let (first, second) = if a.id() < b.id() { (a, b) } else { (b, a) };
            Ok((root, first, second))
        })
        .and_then(Acted::executed)
        .unwrap();
    let calls = Mutex::new([0; 3]);
    editor
        .act(Run::fresh(who, Change {}), |d, _| {
            d.edit_ordered(
                &[0_usize, 1, 2],
                |v, &item| {
                    calls.lock().unwrap()[item] += 1;
                    let omitted = match item {
                        1 => {
                            let walk = v.neighbors::<Link>(root, 1)?;
                            assert_eq!(walk.steps()[0].1.id()?, first);
                            walk.truncated()
                        }
                        2 => v.neighbors_in::<Link>(root, 0)?.truncated(),
                        _ => false,
                    };
                    Ok::<_, Error>((item, omitted))
                },
                |s, (item, omitted)| {
                    if item == 0 {
                        s.unrelate::<Link>(root, second)?;
                    }
                    assert!(!omitted);
                    Ok(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(calls.into_inner().unwrap(), [1, 2, 1]);
}
