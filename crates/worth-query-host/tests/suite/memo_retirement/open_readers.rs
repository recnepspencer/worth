//! Whatever is open while memos retire and their blobs are reclaimed keeps
//! reading: it recomputes at worst.

use crate::suite::one_job::DemandOnce;
use worth_query_host::Work;

use super::blobs::{reclaim, sheet, sized};
use super::*;
use crate::suite::directory_open::in_directory;

/// A home that keeps no durable row, with `count` rendered plates.
fn rendered(home: &Home<Press>, ran: &Ran, count: i64) -> Vec<(Id, i64)> {
    let presser = session(home);
    let ids = sized(&plates(&presser, count));
    ran.render(home, &presser.pin().unwrap(), &ids).unwrap();
    ran.take();
    ids
}

fn keeping_none() -> HomeConfig {
    let one = std::num::NonZeroUsize::MIN;
    config().memo_budget(MemoBudget::entries(one).durable_rows(0))
}

fn forget(home: &Home<Press>, rows: usize) {
    assert_eq!(retire(home, WHOLE), step(rows, rows));
    assert_eq!(reclaim(home), rows as u64);
}

#[test]
fn a_pin_taken_before_a_retirement_recomputes_what_it_lost() {
    let ran = Ran::default();
    let home = open(&RamDisk::new(), keeping_none());
    let ids = rendered(&home, &ran, 3);
    let pin = session(&home).pin().unwrap();
    forget(&home, 3);
    ran.render(&home, &pin, &ids).unwrap();
    assert_eq!(ran.take(), [0, 1, 2]);
    // The recomputed rows are durable again.
    assert_eq!(retire(&home, WHOLE), step(3, 3));
}

#[test]
fn previews_open_across_a_retirement_still_answer_and_the_merge_lands() {
    let ran = Ran::default();
    let home = open(&RamDisk::new(), keeping_none());
    let ids = rendered(&home, &ran, 3);
    let presser = session(&home);
    let trial = presser.branches().create("trial").unwrap();
    let (first, _) = ids[0];
    cut(&presser, trial, |d| d.set(first, Plate::SIZE, 7));

    let rows = [first.id()];
    let render = |reads: &Confined<'_, Press>, _: &Work| Ok(sheet(ran.size(reads, first)?)?);
    let reading = || Reading::for_rows(b"sheet", &rows);
    let review = presser.branches().review(trial).unwrap();
    let merged = review.with_candidate(|candidate| {
        forget(&home, 3);
        candidate.ask_once::<Render>(reading(), render)
    });
    assert_eq!(merged.unwrap(), sheet(7).unwrap());

    ran.render(&home, &presser.pin().unwrap(), &ids).unwrap();
    let previewed = presser.preview_act::<Cut, _, _>(
        presser.principal(),
        None,
        |d| d.set(first, Plate::SIZE, 8),
        |_, candidate| {
            assert!(retire(&home, WHOLE).rows_retired > 0);
            assert!(reclaim(&home) > 0);
            candidate.ask_once::<Render>(reading(), render)
        },
    );
    assert_eq!(previewed.unwrap(), sheet(8).unwrap());

    let landed = presser.branches().merge_branch(trial, None, None);
    landed.unwrap();
    let plates: Vec<_> = ids.iter().map(|(id, _)| *id).collect();
    assert_eq!(sizes(&presser, &plates), [7, 1, 2]);
}

#[test]
fn an_isolated_reader_open_across_a_retirement_recomputes_and_refuses_nothing() {
    in_directory("memo-retirement", |path| {
        use worth_query_host::DirectoryMode::CreateOnly;
        let ran = Ran::default();
        let home = Home::<Press>::directory(path, CreateOnly, keeping_none());
        let home = home.open().unwrap().0;
        let ids = rendered(&home, &ran, 3);
        let who = session(&home).principal();
        home.checkpoint().unwrap();
        let isolated = Home::<Press>::open_read_only(path, config()).unwrap();
        let pin = isolated.inspect(who).unwrap();
        let read = |(plate, size): (Id, i64)| {
            let rows = [plate.id()];
            let seen = pin.ask_once::<Render>(Reading::for_rows(b"sheet", &rows), |reads, _| {
                Ok(sheet(ran.size(reads, plate)?)?)
            });
            assert_eq!(seen.unwrap(), sheet(size).unwrap());
            ran.take()
        };
        assert_eq!(read(ids[0]), NONE, "the memo answers while it is stored");
        forget(&home, 3);
        assert_eq!(read(ids[1]), NONE, "its bytes are still in the segment");
        // The writer unlinks a sealed segment nothing live remains in.
        drop(home);
        std::fs::remove_dir_all(path.join("blobs/segments")).unwrap();
        assert_eq!(read(ids[2]), [2], "its output is gone, its plate is not");
    });
}
