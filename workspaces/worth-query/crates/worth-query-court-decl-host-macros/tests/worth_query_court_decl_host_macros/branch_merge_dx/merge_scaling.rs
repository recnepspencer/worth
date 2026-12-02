//! S18: a merge's work follows what changed since its base, not the history
//! behind the base or the records nobody touched, on each medium.
use super::*;
use crate::cost::measure;

/// What one merge changed, read and walked, and what deciding it allocated.
#[derive(Debug)]
struct MergeWork {
    changes: usize,
    records_read: usize,
    commits_walked: usize,
    allocated: (usize, usize),
}

/// A stockroom with `history` commits behind the branch point and `unrelated`
/// further items, whose branches then change the bolt and the nut apart.
fn merge_work(path: Option<PathBuf>, history: usize, unrelated: usize) -> MergeWork {
    let room = Stockroom::open(path, unrelated);
    let main = room.main();
    for turn in 0..history {
        room.edit(main, "nut", Edit::Retitle(format!("nut {turn}")));
    }
    let side = room.cut(main, "side");
    room.edit(side, "bolt", Edit::Retitle("side bolt".to_owned()));
    room.edit(side, "bolt", Edit::Receive(-1));
    room.edit(main, "bolt", Edit::Reshelve("B1".to_owned()));
    room.edit(main, "nut", Edit::Receive(-1));
    let previewed = || match room.preview(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    // The first preview may fill a cache the records share.
    drop(previewed());
    let allocated = measure(|| drop(previewed()));
    let merged = room.merged(main, side);
    MergeWork {
        changes: merged.changes().len(),
        records_read: merged.records_read().expect("the merge says what it read"),
        commits_walked: merged
            .commits_walked()
            .expect("the merge says what it walked"),
        allocated,
    }
}

#[test]
fn a_merge_reads_and_walks_the_same_beside_ten_times_the_history_or_the_records() {
    for directory in [false, true] {
        let path = |label: &str| directory.then(|| home_path(label));
        let base = merge_work(path("scale-base"), 10, 100);
        let history = merge_work(path("scale-history"), 100, 100);
        let records = merge_work(path("scale-records"), 10, 1_000);
        println!("directory {directory}: {base:?} / history {history:?} / records {records:?}");
        assert!(
            [base.allocated, history.allocated, records.allocated]
                .into_iter()
                .all(|(calls, bytes)| calls > 0 && bytes > 0),
            "the global allocator captured each preview on directory {directory}"
        );
        // Two records changed across both sides, and the merge read each once.
        assert_eq!((base.changes, base.records_read), (2, 2));
        for grown in [&history, &records] {
            assert_eq!(
                (grown.changes, grown.records_read, grown.commits_walked),
                (base.changes, base.records_read, base.commits_walked),
                "the walk stops at the base and reads only what changed"
            );
            // Ten times the work would allocate ten times as much. What the
            // deciding thread allocates stays within a tenth of the base on
            // either medium: a Directory Home's custody check reads its
            // obligation ledger in place, and no copy of it grows with the work
            // the Home has done.
            let (calls, bytes) = (grown.allocated.0 * 10, grown.allocated.1 * 10);
            let flat = calls <= base.allocated.0 * 11 && bytes <= base.allocated.1 * 11;
            assert!(flat, "directory {directory}: {grown:?} beside {base:?}");
        }
    }
}
