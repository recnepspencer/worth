//! A rule that reads a declared sum judges the merged ledger: two branches that
//! each issue within an item's stock merge, two that together issue more than
//! it holds do not, and the rule reads only the items a change touches.
use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_host::facade::application_invariants::WorthQueryInvariantProjectionWork as Reads;
use worth_query_host::facade::branches::{
    ConflictKind, ConflictSubject, MergeOutcome, ViolatedRule,
};

use super::item_ledger::evaluations;
use super::*;

/// Record a movement of `sku` on `branch`, and say whether it was admitted.
fn moved(room: &Stockroom, branch: Branch, sku: &str, quantity: i64) -> bool {
    static NEXT_KEY: AtomicU64 = AtomicU64::new(1 << 32);
    let key = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
    let edit = EditStock {
        sku: sku.to_owned(),
        by: key,
        edit: Edit::Move(quantity),
    };
    room.session()
        .on_branch(branch)
        .run_with_key(edit, &key)
        .is_ok()
}

/// Receive 10,000 bolts on the serving branch, then issue `each` from two
/// branches cut from it.
fn issued_apart(room: &Stockroom, each: i64) -> (Branch, Branch) {
    let main = room.main();
    assert!(moved(room, main, "bolt", 10_000), "a receipt is admitted");
    let (left, right) = (room.cut(main, "left"), room.cut(main, "right"));
    for branch in [left, right] {
        assert!(moved(room, branch, "bolt", -each), "each issue is in stock");
    }
    (left, right)
}

fn landed(outcome: Result<MergeOutcome, BranchDenial>) {
    assert!(
        matches!(outcome, Ok(MergeOutcome::Merged { .. })),
        "the merge lands: {outcome:?}"
    );
}

#[test]
fn two_branches_that_each_issue_within_stock_merge_to_what_remains() {
    on_each_medium("ledger-within", |room| {
        let (left, right) = issued_apart(&room, 4_000);
        let main = room.main();
        room.edit(main, "nut", Edit::Retitle("wing nut".to_owned()));
        landed(room.merge(main, left));
        landed(room.merge(main, right));
        let room = room.reopened();
        let main = room.main();
        // 10,000 - 4,000 - 4,000 leaves exactly 2,000.
        assert!(!moved(&room, main, "bolt", -2_001), "2,001 is not on hand");
        assert!(moved(&room, main, "bolt", -2_000), "2,000 is on hand");
    });
}

#[test]
fn two_branches_that_together_overdraw_an_item_refuse_the_merge_by_the_ledger() {
    on_each_medium("ledger-overdrawn", |room| {
        let (left, right) = issued_apart(&room, 6_000);
        let main = room.main();
        room.edit(main, "nut", Edit::Retitle("wing nut".to_owned()));
        landed(room.merge(main, left));
        let room = room.reopened();
        let (main, right) = (room.main(), room.branch("right"));
        // `conflicts` proves the head did not move and the preview agrees.
        let conflicts = room.conflicts(main, right);
        let [conflict] = conflicts.as_slice() else {
            panic!("one rule is violated: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::PostMergeInvariant);
        assert_eq!(conflict.subject().code(), "invariant");
        let ConflictSubject::Invariant {
            rule: ViolatedRule::Declared(rule),
        } = conflict.subject()
        else {
            panic!("a declared rule is named: {:?}", conflict.subject());
        };
        assert!(
            rule.rule_id.as_str().contains("branch-merge-item-ledger"),
            "{rule:?}"
        );
        // What the target holds is what it held: 4,000 remain there.
        assert!(!moved(&room, main, "bolt", -4_001));
        assert!(moved(&room, right, "bolt", -4_000), "the source is intact");
    });
}

/// What the rule read when `sku` received one more.
fn reads_of_a_receipt(room: &Stockroom, sku: &str) -> Reads {
    evaluations();
    assert!(moved(room, room.main(), sku, 1));
    *evaluations()
        .last()
        .expect("the rule evaluated the receipt")
}

#[test]
fn the_ledger_reads_the_touched_items_movements_and_no_others() {
    let read = |unrelated: usize, receipts: usize| {
        let room = Stockroom::open(None, unrelated);
        for item in 0..unrelated {
            let sku = format!("untouched-{item}");
            assert!(moved(&room, room.main(), &sku, 7));
        }
        for _ in 0..receipts {
            assert!(moved(&room, room.main(), "bolt", 1));
        }
        reads_of_a_receipt(&room, "bolt")
    };
    let few = read(2, 1);
    assert_eq!(
        read(20, 1),
        few,
        "unrelated items and movements are not read"
    );
    let more = read(2, 4);
    // Preparation and evaluation each read every movement of the item once:
    // its edge to the item and its quantity.
    assert_eq!(
        more.adjacency_edges_inspected(),
        few.adjacency_edges_inspected() + 3 * 2,
    );
    assert_eq!(more.field_reads(), few.field_reads() + 3 * 2);
}
