use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(WorthIndex)]
#[worth(name = "records.position", on = Entry, ordered(active, end, number))]
pub struct Position;

#[derive(WorthIndex)]
#[worth(name = "records.note", on = Entry, ordered(note))]
pub struct ByNote;

#[derive(Clone, Default)]
pub struct LedgerHooks {
    pub home: Arc<OnceLock<Home<Ledger>>>,
    pub author: Arc<OnceLock<worth_query_decl::EntityId>>,
    pub reader: Arc<OnceLock<worth_query_decl::EntityId>>,
    pub calls: Arc<AtomicUsize>,
    pub runs: Arc<Mutex<usize>>,
    pub answers: Arc<Mutex<Vec<i64>>>,
    pub attempts: Arc<Mutex<Vec<(usize, usize)>>>,
    pub seen: Arc<Mutex<Vec<usize>>>,
    pub grant_clock: Arc<OnceLock<Arc<publication::GrantClock>>>,
}

#[derive(Copy, Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "ledger.change_key")]
#[repr(u8)]
pub enum ChangeKey {
    Farther = 1,
    Closer = 2,
    Remove = 3,
    Move = 4,
    AddTie = 5,
    RemoveTie = 6,
    OtherOwner = 7,
    Empty = 8,
    Outside = 9,
    Pivot = 10,
}

#[worth_query_host::action(
    name = "ledger.probe_owned_pred",
    writes(Book),
    reads(Entry),
    probes(Position)
)]
pub fn probe_owned_pred(
    d: &mut Draft<'_, Ledger, ProbeOwnedPred>,
    book: EntityRef<Book>,
    expected: EntityRef<Entry>,
) -> Result<(), Error> {
    d.edit_ordered(
        &[()],
        |v, _| {
            let hits =
                v.probe_owned::<Position>(book, worth_query_host::OrderedProbe::pred(key(6, 2)))?;
            hits.into_iter()
                .map(|row| row.id())
                .collect::<Result<Vec<_>, Error>>()
        },
        |_, hits| {
            assert_eq!(hits, [expected]);
            Ok(())
        },
    )
}

#[worth_query_host::action(
    name = "ledger.adjacent_gap_step",
    writes(Book, Entry),
    probes(Position),
    with = LedgerHooks
)]
pub fn adjacent_gap_step(
    d: &mut Draft<'_, Ledger, AdjacentGapStep>,
    hooks: &LedgerHooks,
    sign: i64,
    change: ChangeKey,
    expected: worth_query_decl::BoundedVec<i64, 4096>,
) -> Result<(), Error> {
    use ChangeKey::*;
    let query = if sign < 0 {
        worth_query_host::OrderedProbe::pred(key(0, 0)).bounded_below(key(-8, 0))
    } else {
        worth_query_host::OrderedProbe::succ(key(0, 0)).bounded_above(key(8, 9))
    };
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
    let calls = Arc::clone(&hooks.calls);
    d.edit_ordered(
        &[false, true],
        |v, &read| {
            if !read {
                return Ok::<_, Error>(None);
            }
            calls.fetch_add(1, Ordering::Relaxed);
            let rows = if matches!(change, AddTie | RemoveTie) {
                v.probe::<Position>(query.clone())?
            } else {
                v.probe_owned::<Position>(book, query.clone())?
            };
            Ok(Some(
                rows.iter()
                    .map(|row| row.view().unwrap().end * sign)
                    .collect::<Vec<_>>(),
            ))
        },
        |stage, hits| {
            if let Some(hits) = hits {
                assert_eq!(hits, expected.as_slice());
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
}

worth_program! {
    pub struct Ledger;
    name: "ledger",
    resources: [LedgerHooks],
    declare: [
        Position,
        ByNote,
        ByTag,
        Book,
        Entry,
        Change,
        ProbeOwnedPred,
        AdjacentGapStep,
        publication::HiddenCloserStep,
        publication::RacingInsertGapStep,
        publication::WithheldNoteStep,
        publication::GrantAfterOpenStep,
        publication::RevealStep,
        Link,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn ledger(disk: &RamDisk) -> Home<Ledger> {
    worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(disk), config())
        .provide(LedgerHooks::default())
        .open()
        .unwrap()
        .0
}

fn ledger_with_hooks(disk: &RamDisk, hooks: LedgerHooks) -> Home<Ledger> {
    let home = worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(disk), config())
        .provide(hooks.clone())
        .open()
        .unwrap()
        .0;
    let _ = hooks.home.set(home.clone());
    home
}

fn key(parameter: i64, discriminator: i64) -> (bool, i64, i64) {
    (true, parameter, discriminator)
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
    let (seeded, _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(event(1, 6)),
            entry_on_last_op(event(2, 6)),
            entry_on_last_op(event(0, 7)),
            RecordOp::InsertBook { label: 2 },
            entry_on_last_op(event(1, 6)),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (book, a, same, after, b) = (
        seeded.books[0],
        seeded.entries[0],
        seeded.entries[1],
        seeded.entries[2],
        seeded.entries[3],
    );
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    let home = ledger(&disk);
    let editor = home.session(who).unwrap();
    let pin = editor.pin().unwrap();
    let ids = |probe| {
        pin.probe::<Position>(probe)
            .unwrap()
            .into_iter()
            .map(|r| r.id().unwrap())
            .collect::<Vec<_>>()
    };
    let mut ties = vec![a, b];
    ties.sort_by_key(|id| id.id());
    assert_eq!(ids(worth_query_host::OrderedProbe::pred(key(6, 2))), ties);
    assert_eq!(ids(worth_query_host::OrderedProbe::succ(key(6, 0))), ties);
    assert_eq!(
        ids(worth_query_host::OrderedProbe::succ(key(6, 2))),
        [after]
    );
    assert_eq!(
        ids(worth_query_host::OrderedProbe::pred(key(6, 2)).inclusive()),
        [same]
    );
    assert_eq!(
        ids(worth_query_host::OrderedProbe::succ(key(6, 2)).inclusive()),
        [same]
    );
    assert!(
        ids(worth_query_decl::lowering::OrderedProbe::succ(key(6, 2)).bounded_above(key(6, 3)))
            .is_empty()
    );
    editor
        .act(Run::fresh(ProbeOwnedPred { book, expected: a }))
        .and_then(Acted::executed)
        .unwrap();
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
            let hooks = LedgerHooks::default();
            let home = ledger_with_hooks(&RamDisk::new(), hooks.clone());
            let who = principal(&home, "writer", EDITOR);
            let editor = home.session(who).unwrap();
            editor
                .act(Run::fresh(AdjacentGapStep {
                    sign,
                    change,
                    expected: worth_query_decl::BoundedVec::new(expected).unwrap(),
                }))
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!(hooks.calls.load(Ordering::Relaxed), attempts);
        }
    }
}

mod publication;
