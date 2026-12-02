//! S18: a merge's work follows what changed since its base, not the history
//! behind the base or the records nobody touched, on each medium.
use super::*;
use crate::cost::measure;

/// Work reported by one merge and allocations for its preview and publication.
#[derive(Debug)]
struct MergeWork {
    changes: usize,
    records_read: usize,
    commits_walked: usize,
    preview: (usize, usize),
    publication: (usize, usize),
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
    let branches = room.session();
    let branches = branches.branches();
    let mut previewed = None;
    let preview = measure(|| previewed = Some(branches.preview_merge(main, side)));
    let previewed = match previewed.unwrap() {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    let review = previewed.review().expect("a whole preview");
    let mut published = None;
    let publication = measure(|| published = Some(branches.merge(main, side, review)));
    let merged = match published.unwrap() {
        Ok(MergeOutcome::Merged { merged, .. }) => merged,
        other => panic!("the branches merge: {other:?}"),
    };
    MergeWork {
        changes: merged.changes().len(),
        records_read: merged.records_read().expect("the merge says what it read"),
        commits_walked: merged
            .commits_walked()
            .expect("the merge says what it walked"),
        preview,
        publication,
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
        // Two records changed across both sides, and the merge read each once.
        assert_eq!((base.changes, base.records_read), (2, 2));
        for grown in [&history, &records] {
            assert_eq!(
                (grown.changes, grown.records_read, grown.commits_walked),
                (base.changes, base.records_read, base.commits_walked),
                "the walk stops at the base and reads only what changed"
            );
        }
        for (operation, (calls, bytes), grown) in [
            (
                "first preview",
                base.preview,
                [history.preview, records.preview],
            ),
            (
                "publication",
                base.publication,
                [history.publication, records.publication],
            ),
        ] {
            assert!(calls > 0 && bytes > 0, "{operation} was measured");
            for (axis, (more_calls, more_bytes)) in ["history", "records"].into_iter().zip(grown) {
                assert!(
                    more_calls > 0
                        && more_bytes > 0
                        && more_calls * 10 <= calls * 11
                        && more_bytes * 10 <= bytes * 11,
                    "directory {directory}, {operation}, {axis}: \
                     {more_calls} calls / {more_bytes} B beside {calls} calls / {bytes} B"
                );
            }
        }
    }
}
