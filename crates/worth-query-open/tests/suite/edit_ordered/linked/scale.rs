//! Count discovery and every speculative and replacement lookup. The
//! sentinel is evaluated in the same wave and must never be retried.
use super::*;
use std::sync::Mutex;
use worth_query_decl::EntityRef;

#[derive(Clone, Copy, Debug)]
enum Edit {
    Insert,
    Move,
    Suppress,
    Delete,
}

#[test]
fn changing_a_box_only_rechecks_its_old_and_new_neighbors() {
    for cold in [false, true] {
        let mut baseline = [0; 12];
        for n in [50_i32, 500, 5000] {
            let disk = RamDisk::new();
            let mut home = open(&disk);
            let who = principal(&home, "writer", EDITOR);
            let ((book, anchors), _) = home
                .session(who)
                .unwrap()
                .act(Run::fresh(who, Change {}), |d, _| {
                    let book = d.insert(Book { label: 1 })?;
                    let mut ids = Vec::new();
                    for i in 0..n {
                        ids.push(d.insert_owned(book, entry(i64::from(4 * i)))?);
                    }
                    Ok((book, ids))
                })
                .and_then(Acted::executed)
                .unwrap();
            for (position, at) in [0, n / 2, n - 2].into_iter().enumerate() {
                let mut subject: Option<EntityRef<Entry>> = None;
                let i = usize::try_from(at).unwrap();
                let (old, new, control) = (anchors[i], anchors[i + 1], anchors[5]);
                for (op, edit) in [Edit::Insert, Edit::Move, Edit::Suppress, Edit::Delete]
                    .into_iter()
                    .enumerate()
                {
                    if cold {
                        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
                        drop(home);
                        let (reopened, report) =
                            worth_query_open::HomeBuilder::new(RamMedia::new(&disk), config())
                                .open()
                                .unwrap();
                        assert!(report.from_checkpoint);
                        home = reopened;
                    }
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
                    let current = subject;
                    let calls = Mutex::new([0; 4]);
                    let mut units = 0;
                    home.session(who)
                        .unwrap()
                        .act(Run::fresh(who, Change {}), |d, _| {
                            let mut neighbors = Vec::new();
                            d.edit_ordered(
                                &[()],
                                |v, _| {
                                    let before = match current {
                                        Some(id) => v.read_field(id, Entry::AREA)?,
                                        None => None,
                                    };
                                    let mut affected = Vec::new();
                                    for region in before.into_iter().chain(next) {
                                        for hit in v.probe_owned::<ByArea>(
                                            book,
                                            &IndexProbe::overlapping(region)?,
                                        )? {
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
                            d.edit_ordered(
                                &items,
                                |v, &item| {
                                    let mut nearby = Vec::new();
                                    if item > 0 {
                                        let center = neighbors[item - 1];
                                        let region = v.read_field(center, Entry::AREA)?.unwrap();
                                        for hit in v.probe_owned::<ByArea>(
                                            book,
                                            &IndexProbe::overlapping(region)?,
                                        )? {
                                            if hit.id()? != center {
                                                nearby.push((hit.id()?, hit.view()?.active));
                                            }
                                        }
                                    }
                                    calls.lock().unwrap()[item] +=
                                        v.work().ledger().work_units().max(1);
                                    Ok::<_, Error>((item, nearby))
                                },
                                |stage, (item, nearby)| {
                                    if item == 0 {
                                        match edit {
                                            Edit::Insert => {
                                                let mut record = entry(i64::from(4 * at + 1));
                                                record.area = next.unwrap();
                                                subject = Some(stage.insert_owned(book, record)?);
                                            }
                                            Edit::Move => stage.set(
                                                current.unwrap(),
                                                Entry::AREA,
                                                next.unwrap(),
                                            )?,
                                            Edit::Suppress => {
                                                stage.set(current.unwrap(), Entry::ACTIVE, false)?
                                            }
                                            Edit::Delete => stage.delete(current.unwrap())?,
                                        }
                                    } else {
                                        let id = neighbors[item - 1];
                                        let want = match edit {
                                            Edit::Insert if id == old => {
                                                vec![(subject.unwrap(), true)]
                                            }
                                            Edit::Move if id == new => {
                                                vec![(subject.unwrap(), true)]
                                            }
                                            Edit::Suppress if id == new => {
                                                vec![(subject.unwrap(), false)]
                                            }
                                            Edit::Insert
                                            | Edit::Move
                                            | Edit::Suppress
                                            | Edit::Delete => vec![],
                                        };
                                        assert_eq!(nearby, want);
                                    }
                                    Ok(())
                                },
                            )
                        })
                        .and_then(Acted::executed)
                        .unwrap();
                    let work = calls.into_inner().unwrap();
                    // Each lookup costs one plus its hits. The control sees
                    // itself once. Each affected anchor sees both prefixes.
                    assert_eq!(work[expected.len() + 1], 2);
                    for cost in &work[1..=expected.len()] {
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
