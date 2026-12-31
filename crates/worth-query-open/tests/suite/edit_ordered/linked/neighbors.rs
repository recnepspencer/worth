use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_query_host::SnapshotRead;

#[derive(WorthManagedIndex)]
#[worth(name = "records.position", on = Entry, ordered(active, end, number))]
pub struct Position;

#[derive(WorthManagedIndex)]
#[worth(name = "records.note", on = Entry, ordered(note))]
pub struct ByNote;

worth_program! {
    pub struct Ledger;
    name: "ledger",
    entities: [Book,Entry],
    relations: [Link],
    indexes: [Position,ByNote,ByTag],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn ledger(disk: &RamDisk) -> Home<Ledger> {
    worth_query_open::HomeBuilder::new(RamMedia::new(disk), config())
        .open()
        .unwrap()
        .0
}

fn key(parameter: i64, discriminator: i64) -> Vec<Value> {
    vec![
        Value::Bool(true),
        Value::Int(parameter),
        Value::Int(discriminator),
    ]
}

fn event(number: i64, end: i64) -> Entry {
    Entry {
        end,
        ..entry(number)
    }
}

#[test]
fn predecessor_and_successor_choose_the_full_key_and_all_visible_ties_after_reopen() {
    let disk = RamDisk::new();
    let home = ledger(&disk);
    let who = principal(&home, "writer", EDITOR);
    let ((book, a, b, same, after), _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let other = d.insert(Book { label: 2 })?;
            let a = d.insert_owned(book, event(1, 6))?;
            let b = d.insert_owned(other, event(1, 6))?;
            let same = d.insert_owned(book, event(2, 6))?;
            let after = d.insert_owned(book, event(0, 7))?;
            Ok((book, a, b, same, after))
        })
        .and_then(Acted::executed)
        .unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    let home = ledger(&disk);
    let editor = home.session(who).unwrap();
    let pin = editor.pin().unwrap();
    let ids = |probe| {
        pin.probe::<Position>(&probe)
            .unwrap()
            .into_iter()
            .map(|r| r.id().unwrap())
            .collect::<Vec<_>>()
    };
    let mut ties = vec![a, b];
    ties.sort_by_key(|id| id.id());
    assert_eq!(ids(IndexProbe::pred(key(6, 2))), ties);
    assert_eq!(ids(IndexProbe::succ(key(6, 0))), ties);
    assert_eq!(ids(IndexProbe::succ(key(6, 2))), [after]);
    assert_eq!(
        ids(IndexProbe::Predecessor {
            key: key(6, 2),
            inclusive: true,
            lower: None
        }),
        [same]
    );
    assert_eq!(
        ids(IndexProbe::Successor {
            key: key(6, 2),
            inclusive: true,
            upper: None
        }),
        [same]
    );
    assert!(ids(IndexProbe::Successor {
        key: key(6, 2),
        inclusive: false,
        upper: Some(key(6, 3))
    })
    .is_empty());
    for invalid in [
        IndexProbe::pred([Value::Int(6)]),
        IndexProbe::succ([Value::Bool(true), Value::UInt(6), Value::Int(3)]),
        IndexProbe::Predecessor {
            key: key(6, 2),
            inclusive: true,
            lower: Some(vec![Value::text("6")]),
        },
    ] {
        assert!(matches!(
            pin.probe::<Position>(&invalid),
            Err(ref e) if e.code() == "HOST_UNSUPPORTED"));
    }
    editor
        .act(Run::fresh(who, Change {}), |d, _| {
            d.edit_ordered(
                &[()],
                |v, _| {
                    let hits = v.probe_owned::<Position>(book, &IndexProbe::pred(key(6, 2)))?;
                    hits.into_iter()
                        .map(|row| row.id())
                        .collect::<Result<Vec<_>, Error>>()
                },
                |_, hits| {
                    assert_eq!(hits, [a]);
                    Ok(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
}

#[derive(Copy, Clone)]
enum ChangeKey {
    Farther,
    Closer,
    Remove,
    Move,
    AddTie,
    RemoveTie,
    OtherOwner,
    Empty,
    Outside,
    Pivot,
}

#[test]
fn predecessor_and_successor_retry_only_for_changes_in_the_adjacent_gap() {
    use ChangeKey::*;
    for sign in [-1, 1] {
        for (change, expected, attempts) in [
            (Farther, vec![4], 1),
            (Closer, vec![2], 2),
            (Remove, vec![], 2),
            (Move, vec![6], 2),
            (AddTie, vec![4, 4], 2),
            (RemoveTie, vec![4], 2),
            (OtherOwner, vec![], 1),
            (Empty, vec![4], 2),
            (Outside, vec![], 1),
            (Pivot, vec![4], 1),
        ] {
            let home = ledger(&RamDisk::new());
            let who = principal(&home, "writer", EDITOR);
            let editor = home.session(who).unwrap();
            let calls = AtomicUsize::new(0);
            let query = if sign < 0 {
                IndexProbe::Predecessor {
                    key: key(0, 0),
                    lower: Some(key(-8, 0)),
                    inclusive: false,
                }
            } else {
                IndexProbe::Successor {
                    key: key(0, 0),
                    upper: Some(key(8, 9)),
                    inclusive: false,
                }
            };
            editor
                .act(Run::fresh(who, Change {}), |d, _| {
                    let book = d.insert(Book { label: 1 })?;
                    let other = d.insert(Book { label: 2 })?;
                    let nearest = if matches!(change, Empty | OtherOwner | Outside) {
                        None
                    } else {
                        Some(d.insert_owned(book, event(1, sign * 4))?)
                    };
                    if matches!(change, RemoveTie) {
                        d.insert_owned(other, event(1, sign * 4))?;
                    }
                    d.edit_ordered(
                        &[false, true],
                        |v, &read| {
                            if !read {
                                return Ok::<_, Error>(None);
                            }
                            calls.fetch_add(1, Ordering::Relaxed);
                            let rows = if matches!(change, AddTie | RemoveTie) {
                                v.probe::<Position>(&query)?
                            } else {
                                v.probe_owned::<Position>(book, &query)?
                            };
                            Ok(Some(
                                rows.iter()
                                    .map(|row| row.view().unwrap().end * sign)
                                    .collect::<Vec<_>>(),
                            ))
                        },
                        |stage, hits| {
                            if let Some(hits) = hits {
                                assert_eq!(hits, expected);
                                return Ok(());
                            }
                            match change {
                                Farther => {
                                    stage.insert_owned(book, event(2, sign * 7))?;
                                }
                                Closer => {
                                    stage.insert_owned(book, event(2, sign * 2))?;
                                }
                                Remove | RemoveTie => stage.delete(nearest.unwrap())?,
                                Move => stage.set(nearest.unwrap(), Entry::END, sign * 6)?,
                                AddTie | OtherOwner => {
                                    stage.insert_owned(other, event(1, sign * 4))?;
                                }
                                Empty => {
                                    stage.insert_owned(book, event(1, sign * 4))?;
                                }
                                Outside => {
                                    stage.insert_owned(book, event(1, sign * 9))?;
                                }
                                Pivot => {
                                    stage.insert_owned(book, event(0, 0))?;
                                }
                            }
                            Ok(())
                        },
                    )
                })
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!(calls.load(Ordering::Relaxed), attempts);
        }
    }
}

mod publication;
