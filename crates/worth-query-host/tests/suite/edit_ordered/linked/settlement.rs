use super::*;
use std::sync::Mutex;

#[test]
fn an_insert_into_an_empty_range_replaces_the_speculative_answer() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let calls = Mutex::new([0; 4]);
    let (root, _) = editor
        .act::<Change, _>(Run::Fresh, who, None, |d| {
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
fn deleting_a_linked_row_keeps_the_basis_and_rechecks_the_candidate() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let ((root, leaf), _) = editor
        .act::<Change, _>(Run::Fresh, who, None, |d| {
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
        .act::<Change, _>(Run::Fresh, who, None, |d| {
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
        .act::<Change, _>(Run::Fresh, who, None, |d| {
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
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let refused = d.edit_ordered(
                &[false, true],
                |view, &probe| {
                    if probe
                        && view
                            .probe::<BySpan>(&IndexProbe::Stab(Value::Int(70)))?
                            .is_empty()
                    {
                        return Err(Error::NotFound(root.id()));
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
                Err(Error::NotFound(_)) => answers.push(false),
                Ok(()) => answers.push(true),
                Err(e) => return Err(e),
            }
            if answers.len() == 1 {
                assert_eq!(d.field(leaf, Entry::NUMBER)?, Some(1));
                home.session(who)?
                    .act::<Change, _>(Run::Fresh, who, None, |other| {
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
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let a = d.insert(Book { label: 1 })?;
            let b = d.insert(Book { label: 2 })?;
            let id = d.insert_owned(a, entry(5))?;
            Ok((a, b, id))
        })
        .and_then(Acted::executed)
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let calls = Mutex::new(0);
    open(&disk)
        .session(who)
        .unwrap()
        .act::<Change, _>(Run::Fresh, who, None, |d| {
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
