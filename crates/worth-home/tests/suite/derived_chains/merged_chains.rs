//! A merge works out only the links whose inputs it changes. The rows main
//! wrote since the fork take the merge's stamp, but hold what they held.
use super::super::fixture::unbounded_work;
use super::*;
use std::sync::Mutex;
use worth_home::ForkNote;
use worth_relational::{DurabilityPolicy, Resolutions};

type Ran = Arc<Mutex<Vec<EntityId>>>;

fn counted(disk: &RamDisk, ran: &Ran) -> Home {
    let ran = ran.clone();
    chain_home_on(disk, move |link| ran.lock().unwrap().push(link))
}

fn take(ran: &Ran) -> Vec<EntityId> {
    std::mem::take(&mut *ran.lock().unwrap())
}

#[test]
fn a_merge_runs_each_link_below_a_change_once_and_no_other() {
    let (disk, ran) = (RamDisk::new(), Ran::default());
    let home = counted(&disk, &ran);
    let edited = chain(&home, 4);
    let made = ran.lock().unwrap().len();
    let work = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(work, |tx| tx.put(edited[1], VALUE, int(5)))
        .unwrap();
    assert_eq!(take(&ran)[made..], edited[1..]);
    // Main edits the end of the chain, and writes a chain of its own.
    home.act(MAIN, |tx| tx.put(edited[3], VALUE, int(7)))
        .unwrap();
    let untouched = chain(&home, 3);
    take(&ran);

    let none = Resolutions::new();
    let preview = home
        .preview_merge(MAIN, work, &none, &unbounded_work())
        .unwrap();
    assert!(preview.conflicts.is_empty());
    assert_eq!(take(&ran), edited[1..]);
    assert!(home
        .preview_merge(MAIN, work, &none, &unbounded_work())
        .unwrap()
        .conflicts
        .is_empty());
    home.merge_branch(MAIN, work, &Default::default(), None)
        .unwrap();
    assert_eq!(take(&ran), [], "worked out for the preview");
    let expected = [1, 6, 7, 14, 1, 2, 3];
    let totals = |home: &Home| {
        let links = edited.iter().chain(&untouched);
        links.map(|&link| total(home, link)).collect::<Vec<_>>()
    };
    assert_eq!(totals(&home), expected);

    drop(home);
    let home = counted(&disk, &ran);
    assert_eq!((totals(&home), take(&ran)), (expected.to_vec(), vec![]));
    home.act(MAIN, |tx| tx.put(untouched[2], VALUE, int(4)))
        .unwrap();
    assert_eq!(take(&ran), untouched[2..]);
}
