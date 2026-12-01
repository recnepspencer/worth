//! What a diff reports, and what it reads to report it.
use worth_query_host::facade::branches::{RecordChange, SemanticChange};

use super::*;
use crate::cost::measure;

fn refs(names: [&str; 2]) -> [RefSpec; 2] {
    names.map(|name| RefSpec::Branch(named(name)))
}

#[test]
fn a_diff_lists_net_changes_in_pages_and_reads_back_the_other_way() {
    on_each_medium("diff", |room| {
        let main = room.main();
        room.cut(main, "before");
        room.edit(main, "bolt", Edit::Receive(-20));
        room.edit(main, "bolt", Edit::Retitle("other".to_owned()));
        room.edit(main, "bolt", Edit::Retitle("bolt".to_owned()));
        room.edit(main, "nut", Edit::Label("cold".to_owned()));
        room.edit(
            main,
            "washer",
            Edit::Stock {
                title: "washer".to_owned(),
                on_hand: 1,
            },
        );
        room.cut(main, "after");
        let room = room.reopened();
        let session = room.session();
        let branches = session.branches();
        let [before, after] = refs(["before", "after"]);
        let diff = branches.diff(&before, &after).expect("a diff");
        let [counted, born, labelled] = diff.changes() else {
            panic!("three net changes: {diff:?}");
        };
        let SemanticChange::Field { column, .. } = counted else {
            panic!("the retitled bolt nets to its count: {counted:?}");
        };
        assert_eq!(column.field(), "OnHand");
        assert!(matches!(
            born,
            SemanticChange::Entity { change: RecordChange::Added, entity, .. } if entity.kind() == Some("Item")
        ));
        assert!(matches!(
            labelled,
            SemanticChange::Relation { change: RecordChange::Added, relation, .. }
                if relation == "Labelled"
        ));
        let (mut paged, mut cursor) = (Vec::new(), None);
        loop {
            let page = diff.page(cursor, 2);
            assert!(page.changes().len() <= 2);
            paged.extend_from_slice(page.changes());
            cursor = page.next();
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(paged, diff.changes());

        let back = branches.diff(&after, &before).expect("a diff back");
        assert_eq!(back.changes().len(), 3);
        let same = branches.diff(&after, &after).expect("a diff of one commit");
        assert!(same.changes().is_empty());
    });
}

/// A preview changes nothing and reports what the merge then does.
#[test]
fn a_preview_reports_the_changes_the_merge_makes() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", Edit::Receive(-20));
        room.edit(main, "bolt", Edit::Receive(-20));
        let Ok(PreviewOutcome::Preview(preview)) = room.preview(main, side) else {
            panic!("the preview decides");
        };
        assert_eq!(room.on_hand(main, "bolt"), 80, "nothing moved");
        assert_eq!(room.merged(main, side).changes(), preview.changes());
        assert_eq!(room.on_hand(main, "bolt"), 60);
    });
}

/// What one diff and one preview report, read and allocate with `unrelated`
/// further items stored.
struct Cost {
    reported: [usize; 2],
    records_read: [Option<usize>; 2],
    commits_walked: [Option<usize>; 2],
    /// Calls and bytes, of the diff and of the preview.
    allocated: [(usize, usize); 2],
}

fn cost(unrelated: usize) -> Cost {
    let room = Stockroom::open(None, unrelated);
    let (main, side) = (room.main(), room.cut(room.main(), "side"));
    room.cut(main, "base");
    for (branch, sku) in [(main, "bolt"), (side, "nut")] {
        room.edit(branch, sku, Edit::Receive(-20));
        room.edit(branch, sku, Edit::Label("cold".to_owned()));
        room.edit(branch, sku, Edit::Retitle("changed".to_owned()));
    }
    let session = room.session();
    let branches = session.branches();
    let [base, changed] = refs(["base", "side"]);
    let compared = || branches.diff(&base, &changed).expect("a diff");
    let previewed = || match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    // The first of each may fill a cache the records share.
    let (diff, preview) = (compared(), previewed());
    Cost {
        reported: [diff.changes().len(), preview.changes().len()],
        records_read: [diff.records_read(), preview.records_read()],
        commits_walked: [diff.commits_walked(), preview.commits_walked()],
        allocated: [measure(|| drop(compared())), measure(|| drop(previewed()))],
    }
}

/// Work is bounded by the records touched, not by the records stored: a scan
/// of ten times the records allocates ten times as much.
#[test]
fn a_diff_and_a_preview_cost_as_much_beside_ten_times_the_records() {
    let (small, large) = (cost(200), cost(2_000));
    assert_eq!(small.reported, [3, 3]);
    assert_eq!(small.reported, large.reported);
    assert_eq!(small.records_read, large.records_read);
    assert_eq!(small.commits_walked, large.commits_walked);
    for (kind, read) in ["diff", "preview"].iter().zip(small.records_read) {
        let read = read.expect("the owner is told what was read");
        assert!(read <= 4, "a {kind} reads what changed, not {read} records");
    }
    let sides = small.allocated.iter().zip(&large.allocated);
    for (kind, (small, large)) in ["diff", "preview"].iter().zip(sides) {
        println!(
            "{kind}: {} calls / {} B at 1x, {} calls / {} B at 10x",
            small.0, small.1, large.0, large.1
        );
        assert!(
            small.0 > 0 && large.0 * 10 <= small.0 * 12,
            "{kind} calls grow"
        );
        assert!(large.1 * 10 <= small.1 * 12, "{kind} bytes grow");
    }
}
