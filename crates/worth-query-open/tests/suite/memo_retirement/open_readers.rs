//! Whatever is open while memos retire and their blobs are reclaimed keeps
//! reading: it recomputes at worst.

use super::blobs::{reclaim, render, sheet, sized};
use super::*;
use crate::suite::directory_open::in_directory;

/// A home that keeps no durable row, with `count` rendered plates.
fn rendered(home: &Home<Press>, ran: &Ran, count: i64) -> Vec<(Id, i64)> {
    let presser = session(home);
    let ids = sized(&plates(&presser, count));
    render(home, &presser.pin().unwrap(), &ids).unwrap();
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
    let home = ran.open(&RamDisk::new(), keeping_none());
    let ids = rendered(&home, &ran, 3);
    let pin = session(&home).pin().unwrap();
    forget(&home, 3);
    render(&home, &pin, &ids).unwrap();
    assert_eq!(ran.take(), [0, 1, 2]);
    // The recomputed rows are durable again.
    assert_eq!(retire(&home, WHOLE), step(3, 3));
}

#[test]
fn previews_open_across_a_retirement_still_answer_and_the_merge_lands() {
    let ran = Ran::default();
    let home = ran.open(&RamDisk::new(), keeping_none());
    let ids = rendered(&home, &ran, 3);
    let presser = session(&home);
    let trial = presser.branches().create("trial").unwrap();
    let (first, _) = ids[0];
    cut(
        &presser,
        trial,
        CutOp::SetSize {
            plate: first,
            size: 7,
        },
    );

    let sheet_of = || Rendering::Of(first);
    let review = presser
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(trial))
        .unwrap();
    let merged = review.with_candidate(|candidate| {
        forget(&home, 3);
        candidate.once::<Render>(sheet_of())
    });
    assert_eq!(merged.unwrap(), sheet(7).unwrap());

    render(&home, &presser.pin().unwrap(), &ids).unwrap();
    let previewed = presser
        .with(Cut {
            op: CutOp::SetSize {
                plate: first,
                size: 8,
            },
        })
        .and_then(|staged| {
            staged.into_inspected(|_, candidate| {
                assert!(retire(&home, WHOLE).rows_retired > 0);
                assert!(reclaim(&home) > 0);
                candidate.once::<Render>(sheet_of())
            })
        });
    assert_eq!(previewed.unwrap(), sheet(8).unwrap());

    let landed = presser.branches().merge_branch(trial, None, None);
    landed.unwrap();
    let plates: Vec<_> = ids.iter().map(|(id, _)| *id).collect();
    assert_eq!(sizes(&presser, &plates), [7, 1, 2]);
}

#[test]
fn an_isolated_reader_open_across_a_retirement_recomputes_and_refuses_nothing() {
    in_directory("memo-retirement", |path| {
        use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};
        let ran = Ran::default();
        let home =
            worth_query_open::HomeBuilder::<Press>::directory(path, CreateOnly, keeping_none());
        let home = Press::installed(home, &ran);
        let home = home.open().unwrap().0;
        let ids = rendered(&home, &ran, 3);
        let who = session(&home).principal();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let isolated =
            worth_query_open::HomeBuilder::<Press>::directory(path, ExistingOnly, config());
        let isolated = Press::installed(isolated, &ran).open_read_only().unwrap();
        let pin = isolated.inspect(who).unwrap();
        let read = |(plate, size): (Id, i64)| {
            let seen = pin.once::<Render>(Rendering::Of(plate));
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
