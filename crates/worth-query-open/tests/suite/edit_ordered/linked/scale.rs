//! Count discovery and every speculative and replacement lookup. The
//! sentinel is evaluated in the same wave and must never be retried.
use super::*;
use worth_query_decl::EntityRef;

#[derive(Clone, Copy, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "records.scale_edit")]
#[repr(u8)]
pub enum Edit {
    Insert = 1,
    Move = 2,
    Suppress = 3,
    Delete = 4,
}

#[worth_query_host::action(
    name = "records.scale_step",
    writes(Entry),
    probes(ByArea),
    with = RecordsHooks
)]
pub fn scale_step(
    d: &mut Draft<'_, Records, ScaleStep>,
    hooks: &RecordsHooks,
    book: EntityRef<Book>,
    at: i32,
    edit: Edit,
    old: EntityRef<Entry>,
    new: EntityRef<Entry>,
    control: EntityRef<Entry>,
) -> Result<(), Error> {
    let next = match edit {
        Edit::Insert => Some(area(4 * at)),
        Edit::Move => Some(area(4 * (at + 1))),
        Edit::Suppress | Edit::Delete => None,
    };
    let expected = match edit {
        Edit::Insert => vec![old],
        Edit::Move => vec![old, new],
        Edit::Suppress | Edit::Delete => vec![new],
    };
    let current = *hooks.scale_subject.lock().unwrap();
    let mut neighbors = Vec::new();
    let mut units = 0;
    d.edit_ordered(
        &[()],
        |v, _| {
            let before = match current {
                Some(id) => v.read_field(id, Entry::AREA)?,
                None => None,
            };
            let mut affected = Vec::new();
            for region in before.into_iter().chain(next) {
                for hit in v.probe_owned::<ByArea>(book, region)? {
                    let id = hit.id()?;
                    if Some(id) != current && !affected.contains(&id) {
                        affected.push(id);
                    }
                }
            }
            Ok::<_, Error>((affected, v.work().ledger().work_units()))
        },
        |_, (ids, spent)| {
            neighbors = ids;
            units += spent;
            Ok(())
        },
    )?;
    assert_eq!(neighbors, expected);
    neighbors.push(control);
    let items: Vec<_> = (0..=neighbors.len()).collect();
    let calls = Arc::clone(&hooks.scale_calls);
    let subject_slot = Arc::clone(&hooks.scale_subject);
    d.edit_ordered(
        &items,
        |v, &item| {
            let mut nearby = Vec::new();
            if item > 0 {
                let center = neighbors[item - 1];
                let region = v.read_field(center, Entry::AREA)?.unwrap();
                for hit in v.probe_owned::<ByArea>(book, region)? {
                    if hit.id()? != center {
                        nearby.push((hit.id()?, hit.view()?.active));
                    }
                }
            }
            calls.lock().unwrap()[item] += v.work().ledger().work_units().max(1);
            Ok::<_, Error>((item, nearby))
        },
        |stage, (item, nearby)| {
            if item == 0 {
                match edit {
                    Edit::Insert => {
                        let mut record = entry(i64::from(4 * at + 1));
                        record.area = next.unwrap();
                        *subject_slot.lock().unwrap() = Some(stage.insert_owned(book, record)?);
                    }
                    Edit::Move => stage.set(current.unwrap(), Entry::AREA, next.unwrap())?,
                    Edit::Suppress => stage.set(current.unwrap(), Entry::ACTIVE, false)?,
                    Edit::Delete => stage.delete(current.unwrap())?,
                }
            } else {
                let id = neighbors[item - 1];
                let subject = *subject_slot.lock().unwrap();
                let want = match edit {
                    Edit::Insert if id == old => vec![(subject.unwrap(), true)],
                    Edit::Move if id == new => vec![(subject.unwrap(), true)],
                    Edit::Suppress if id == new => vec![(subject.unwrap(), false)],
                    Edit::Insert | Edit::Move | Edit::Suppress | Edit::Delete => vec![],
                };
                assert_eq!(nearby, want);
            }
            Ok(())
        },
    )?;
    *hooks.scale_units.lock().unwrap() = units;
    Ok(())
}

#[test]
fn changing_a_box_only_rechecks_its_old_and_new_neighbors() {
    for cold in [false, true] {
        let mut baseline = [0; 12];
        for n in [50_i32, 500, 5000] {
            let disk = RamDisk::new();
            let mut hooks = RecordsHooks::default();
            let mut home =
                worth_query_open::HomeBuilder::<Records>::new(RamMedia::new(&disk), config())
                    .provide(hooks.clone())
                    .open()
                    .unwrap()
                    .0;
            let who = principal(&home, "writer", EDITOR);
            let mut ops = vec![RecordOp::InsertBook { label: 1 }];
            for i in 0..n {
                ops.push(entry_on_last_op(entry(i64::from(4 * i))));
            }
            let (seeded, _) = home
                .session(who)
                .unwrap()
                .act(Run::fresh(Change::ops(ops)))
                .and_then(Acted::executed)
                .unwrap();
            let (book, anchors) = (seeded.books[0], seeded.entries);
            for (position, at) in [0, n / 2, n - 2].into_iter().enumerate() {
                *hooks.scale_subject.lock().unwrap() = None;
                let i = usize::try_from(at).unwrap();
                let (old, new, control) = (anchors[i], anchors[i + 1], anchors[5]);
                for (op, edit) in [Edit::Insert, Edit::Move, Edit::Suppress, Edit::Delete]
                    .into_iter()
                    .enumerate()
                {
                    let carried_subject = *hooks.scale_subject.lock().unwrap();
                    if cold {
                        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
                        drop(home);
                        hooks = RecordsHooks::default();
                        *hooks.scale_subject.lock().unwrap() = carried_subject;
                        let (reopened, report) = worth_query_open::HomeBuilder::<Records>::new(
                            RamMedia::new(&disk),
                            config(),
                        )
                        .provide(hooks.clone())
                        .open()
                        .unwrap();
                        assert!(report.from_checkpoint);
                        home = reopened;
                    }
                    *hooks.scale_calls.lock().unwrap() = [0; 4];
                    *hooks.scale_units.lock().unwrap() = 0;
                    let expected_len = match edit {
                        Edit::Insert => 1,
                        Edit::Move => 2,
                        Edit::Suppress | Edit::Delete => 1,
                    };
                    home.session(who)
                        .unwrap()
                        .act(Run::fresh(ScaleStep {
                            book,
                            at,
                            edit,
                            old,
                            new,
                            control,
                        }))
                        .and_then(Acted::executed)
                        .unwrap();
                    let work = *hooks.scale_calls.lock().unwrap();
                    let mut units = *hooks.scale_units.lock().unwrap();
                    // Each lookup costs one plus its hits. The control sees
                    // itself once. Each affected anchor sees both prefixes.
                    assert_eq!(work[expected_len + 1], 2);
                    for cost in &work[1..=expected_len] {
                        assert_eq!(*cost, if matches!(edit, Edit::Suppress) { 6 } else { 5 });
                    }
                    units += work[1..].iter().sum::<u64>();
                    assert_eq!(
                        units,
                        [9, 17, 11, 10][op],
                        "cold={cold} n={n} position={position} edit={edit:?}"
                    );
                    let reference = &mut baseline[position * 4 + op];
                    if n == 50 {
                        *reference = units;
                    }
                    assert!(units > 0 && units * 100 <= *reference * 115);
                }
            }
        }
    }
}
