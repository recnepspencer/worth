use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[worth_query_host::action(
    name = "records.empty_range_step",
    writes(Book, Entry, Link),
    probes(ByTag, BySpan),
    with = RecordsHooks
)]
pub fn empty_range_step(
    d: &mut Draft<'_, Records, EmptyRangeStep>,
    hooks: &RecordsHooks,
) -> Result<EntityRef<Entry>, Error> {
    let book = d.insert(Book { label: 0 })?;
    let root = d.insert_owned(book, entry(90))?;
    let calls = Arc::clone(&hooks.calls4);
    d.edit_ordered(
        &[0_usize, 1, 2, 3],
        |view, &item| {
            calls.lock().unwrap()[item] += 1;
            let answer = match item {
                1 => view
                    .probe::<ByTag>(worth_query_host::SetProbe::Range(6, 8))?
                    .len(),
                2 => usize::from(view.neighbors::<Link>(root, 0)?.truncated()),
                3 => view.probe::<BySpan>(42)?.len(),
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
}

#[worth_query_host::action(
    name = "records.inserted_row_step",
    writes(Book, Entry),
    probes(ByArea, BySpan, ByTag),
    with = RecordsHooks
)]
pub fn inserted_row_step(
    d: &mut Draft<'_, Records, InsertedRowStep>,
    hooks: &RecordsHooks,
) -> Result<(), Error> {
    let book = d.insert(Book { label: 0 })?;
    let calls = Arc::clone(&hooks.calls5);
    let found = Arc::clone(&hooks.found);
    d.edit_ordered(
        &[0_usize, 1, 2, 3, 4],
        |view, &item| {
            calls.lock().unwrap()[item] += 1;
            let hits = match item {
                0 => return Ok(None),
                1 => view.probe::<ByArea>(area(7))?,
                2 => view.probe::<BySpan>(8)?,
                3 => {
                    let keys = worth_query_host::SetProbe::Range(16, 18);
                    view.probe::<ByTag>(keys)?
                }
                _ => view.probe::<ByArea>(area(8))?,
            };
            Ok::<_, Error>(Some(hits.len()))
        },
        |stage, answer| {
            match answer {
                Some(count) => found.lock().unwrap().push(count),
                None => drop(stage.insert_owned(book, entry(7))?),
            }
            Ok(())
        },
    )
}

#[worth_query_host::action(
    name = "records.delete_linked_step",
    writes(Entry, Link),
    probes(ByArea),
    with = RecordsHooks
)]
pub fn delete_linked_step(
    d: &mut Draft<'_, Records, DeleteLinkedStep>,
    hooks: &RecordsHooks,
    root: EntityRef<Entry>,
    leaf: EntityRef<Entry>,
) -> Result<(), Error> {
    let calls = Arc::clone(&hooks.calls4);
    d.edit_ordered(
        &[0_usize, 1, 2, 3],
        |view, &item| {
            calls.lock().unwrap()[item] += 1;
            let n = match item {
                1 => view.neighbors::<Link>(root, 2)?.steps().len(),
                2 => view.probe::<ByArea>(area(7))?.len(),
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
}

#[worth_query_host::action(
    name = "records.caught_probe_refusal_step",
    writes(Entry, Link),
    probes(BySpan),
    with = RecordsHooks
)]
pub fn caught_probe_refusal_step(
    d: &mut Draft<'_, Records, CaughtProbeRefusalStep>,
    hooks: &RecordsHooks,
    book: EntityRef<Book>,
    root: EntityRef<Entry>,
    leaf: EntityRef<Entry>,
) -> Result<(), Error> {
    let refused = d.edit_ordered(
        &[false, true],
        |view, &probe| {
            if probe && view.probe::<BySpan>(70)?.is_empty() {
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
    let mut answers = hooks.answers.lock().unwrap();
    match refused {
        Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound => answers.push(false),
        Ok(()) => answers.push(true),
        Err(e) => return Err(e),
    }
    let first = answers.len() == 1;
    drop(answers);
    if first {
        assert_eq!(d.read_field(leaf, Entry::NUMBER)?, Some(1));
        hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.actor.get().unwrap())?
            .act(Run::fresh(Change::ops([entry_op(book, entry(70))])))?
            .executed()?;
    }
    d.set(root, Entry::END, 10)
}

#[worth_query_host::action(
    name = "records.other_book_step",
    writes(Entry),
    probes(ByTag, BySpan, ByArea),
    with = RecordsHooks
)]
pub fn other_book_step(
    d: &mut Draft<'_, Records, OtherBookStep>,
    hooks: &RecordsHooks,
    a: EntityRef<Book>,
    b: EntityRef<Book>,
    id: EntityRef<Entry>,
) -> Result<(), Error> {
    let calls = Arc::clone(&hooks.single_call);
    d.edit_ordered(
        &[false, true],
        |v, &read| {
            if read {
                *calls.lock().unwrap() += 1;
                for found in [
                    v.probe_owned::<ByTag>(a, worth_query_host::SetProbe::Exact(5))?,
                    v.probe_owned::<BySpan>(a, 6)?,
                    v.probe_owned::<ByArea>(a, area(5))?,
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
}

#[worth_query_host::action(
    name = "records.grid_cell_move_step",
    writes(Book, Entry),
    probes(ByArea),
    with = RecordsHooks
)]
pub fn grid_cell_move_step(
    d: &mut Draft<'_, Records, GridCellMoveStep>,
    hooks: &RecordsHooks,
) -> Result<(), Error> {
    let region = |x| SpatialBox::new([x, 0.1], [x + 0.1, 0.2]).unwrap();
    let book = d.insert(Book { label: 1 })?;
    let mut record = entry(1);
    record.area = region(0.1);
    let id = d.insert_owned(book, record)?;
    let calls = Arc::clone(&hooks.calls4);
    d.edit_ordered(
        &[0_usize, 1, 2, 3],
        |v, &item| {
            calls.lock().unwrap()[item] += 1;
            let x = [0.0, 0.1, 0.4, 0.8][item];
            let n = v.probe_owned::<ByArea>(book, region(x))?.len();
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
}

#[worth_query_host::action(
    name = "records.remove_omitted_edge_step",
    writes(Link),
    reads(Entry),
    with = RecordsHooks
)]
pub fn remove_omitted_edge_step(
    d: &mut Draft<'_, Records, RemoveOmittedEdgeStep>,
    hooks: &RecordsHooks,
    root: EntityRef<Entry>,
    first: EntityRef<Entry>,
    second: EntityRef<Entry>,
) -> Result<(), Error> {
    let calls = Arc::clone(&hooks.calls3);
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
}

#[test]
fn an_insert_into_an_empty_range_replaces_the_speculative_answer() {
    let hooks = RecordsHooks::default();
    let home = open_with_hooks(&RamDisk::new(), hooks.clone()).0;
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let (root, _) = editor
        .act(Run::fresh(EmptyRangeStep {}))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        editor.pin().unwrap().view(root).unwrap().note,
        worth_query_decl::lowering::Disclosed::Present(1)
    );
    assert_eq!(*hooks.calls4.lock().unwrap(), [1, 2, 2, 1]);
}

#[test]
fn an_inserted_row_is_found_by_the_later_box_interval_and_key_that_missed_it() {
    let hooks = RecordsHooks::default();
    let home = open_with_hooks(&RamDisk::new(), hooks.clone()).0;
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    editor
        .act(Run::fresh(InsertedRowStep {}))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(*hooks.found.lock().unwrap(), [1, 1, 1, 0]);
    assert_eq!(*hooks.calls5.lock().unwrap(), [1, 2, 2, 2, 1]);
}

#[test]
fn deleting_a_linked_row_keeps_the_basis_and_rechecks_the_candidate() {
    let hooks = RecordsHooks::default();
    let home = open_with_hooks(&RamDisk::new(), hooks.clone()).0;
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(1)),
            entry_on_last_op(entry(7)),
            RecordOp::RelateEntriesByIdx {
                from_idx: 0,
                to_idx: 1,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (root, leaf) = (seeded.entries[0], seeded.entries[1]);
    editor
        .act(Run::fresh(DeleteLinkedStep { root, leaf }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(*hooks.calls4.lock().unwrap(), [1, 2, 2, 1]);
    assert!(!editor.pin().unwrap().exists(leaf).unwrap());
}

#[test]
fn caught_probe_refusal_fences_a_competing_phantom_and_discards_structural_writes() {
    let hooks = RecordsHooks::default();
    let home = open_with_hooks(&RamDisk::new(), hooks.clone()).0;
    let who = principal(&home, "writer", EDITOR);
    let _ = hooks.actor.set(who);
    let editor = home.session(who).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(0)),
            entry_on_last_op(entry(1)),
            RecordOp::RelateEntriesByIdx {
                from_idx: 0,
                to_idx: 1,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (book, root, leaf) = (seeded.books[0], seeded.entries[0], seeded.entries[1]);
    let (_, commit) = editor
        .act(Run::fresh(CaughtProbeRefusalStep { book, root, leaf }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(commit.attempts(), 2);
    assert_eq!(*hooks.answers.lock().unwrap(), [false, true]);
    assert!(!editor.pin().unwrap().exists(leaf).unwrap());
}

#[test]
fn a_matching_key_in_another_book_neither_appears_nor_invalidates() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "writer", EDITOR);
    let (seeded, _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(5)),
            RecordOp::InsertBook { label: 2 },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (a, b, id) = (seeded.books[0], seeded.books[1], seeded.entries[0]);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    let hooks = RecordsHooks::default();
    open_with_hooks(&disk, hooks.clone())
        .0
        .session(who)
        .unwrap()
        .act(Run::fresh(OtherBookStep { a, b, id }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(*hooks.single_call.lock().unwrap(), 1);
}

#[test]
fn a_move_within_one_grid_cell_invalidates_only_exact_overlap() {
    let hooks = RecordsHooks::default();
    let home = open_with_hooks(&RamDisk::new(), hooks.clone()).0;
    let who = principal(&home, "writer", EDITOR);
    home.session(who)
        .unwrap()
        .act(Run::fresh(GridCellMoveStep {}))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(*hooks.calls4.lock().unwrap(), [1, 2, 2, 1]);
}

#[test]
fn removing_the_omitted_edge_changes_truncation_but_not_the_reverse_range() {
    let hooks = RecordsHooks::default();
    let home = open_with_hooks(&RamDisk::new(), hooks.clone()).0;
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(0)),
            entry_on_last_op(entry(1)),
            entry_on_last_op(entry(2)),
            RecordOp::RelateEntriesByIdx {
                from_idx: 0,
                to_idx: 1,
            },
            RecordOp::RelateEntriesByIdx {
                from_idx: 0,
                to_idx: 2,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (root, a, b) = (seeded.entries[0], seeded.entries[1], seeded.entries[2]);
    let (first, second) = if a.id() < b.id() { (a, b) } else { (b, a) };
    editor
        .act(Run::fresh(RemoveOmittedEdgeStep {
            root,
            first,
            second,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(*hooks.calls3.lock().unwrap(), [1, 2, 1]);
}
