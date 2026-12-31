//! How rows move between buckets: a move tells its two buckets alone, a
//! bucket left empty is removed and re-enters when a row joins it, an edit
//! keeping a row's bucket and value touches nothing, every integer folds
//! whatever its sign, counters fold their totals, and a query need read
//! neither the key nor the value it is grouped and folded by.

use worth_query_host::{Frame, GroupDelta, Pace};
use worth_query_ops::OpsLiveExt;
use worth_query_ops::OpsLiveGroupExt;

use super::super::fixture::text;
use super::{
    account_op, fold, insert, key, region_board, regions, run, world, Account, Board, DeskOp,
    Labels, World,
};

#[test]
fn moving_a_row_between_buckets_tells_only_its_two_buckets() {
    let World { editor, viewer, .. } = world();
    let moved = insert(&editor, "a", "red", 10);
    insert(&editor, "b", "red", 20);
    insert(&editor, "c", "blue", 5);
    insert(&editor, "d", "green", 7);
    let mut board = region_board(&viewer);
    assert!(matches!(board.poll(), Frame::Reset(_)));
    assert_eq!(board.groups.len(), 3);
    run(
        &editor,
        vec![DeskOp::SetAccountRegion {
            row: moved,
            value: key("blue"),
        }],
    );
    let Frame::Delta(changes) = board.poll() else {
        panic!("a move is a delta")
    };
    assert_eq!(
        changes,
        vec![
            GroupDelta::Upsert {
                key: key("blue"),
                aggregate: fold(&[5, 10])
            },
            GroupDelta::Upsert {
                key: key("red"),
                aggregate: fold(&[20])
            },
        ]
    );
    let stats = board.live.stats();
    assert_eq!(
        (stats.last_rows_touched, stats.last_buckets_touched),
        (1, 2)
    );
    assert!(!stats.used_bulk_rebuild);
    assert_eq!(board.groups, regions(&viewer));
}

#[test]
fn a_bucket_left_empty_is_removed_and_re_enters_when_a_row_joins() {
    let World { editor, viewer, .. } = world();
    let only = insert(&editor, "only", "us", 3);
    let other = insert(&editor, "other", "eu", 4);
    let mut board = region_board(&viewer);
    board.poll();
    run(
        &editor,
        vec![DeskOp::SetAccountRegion {
            row: only,
            value: key("eu"),
        }],
    );
    let Frame::Delta(changes) = board.poll() else {
        panic!("a move is a delta")
    };
    assert!(changes.contains(&GroupDelta::Remove { key: key("us") }));
    assert!(!board.groups.contains_key(&key("us")));
    run(
        &editor,
        vec![DeskOp::SetAccountRegion {
            row: other,
            value: key("us"),
        }],
    );
    let Frame::Delta(changes) = board.poll() else {
        panic!("a move is a delta")
    };
    assert!(changes.contains(&GroupDelta::Upsert {
        key: key("us"),
        aggregate: fold(&[4])
    }));
    assert_eq!(board.groups, regions(&viewer));
}

#[test]
fn an_edit_keeping_a_rows_bucket_and_value_touches_no_bucket() {
    let World { editor, viewer, .. } = world();
    let row = insert(&editor, "row", "us", 3);
    for peer in ["p", "q", "r"] {
        insert(&editor, peer, "eu", 1);
    }
    let mut board = region_board(&viewer);
    board.poll();
    run(&editor, vec![DeskOp::SetAccountOpen { row, value: 2 }]);
    assert_eq!(board.wakes(), 1, "the filtered field is watched");
    assert_eq!(board.poll(), Frame::Quiet, "still admitted, alike");
    let stats = board.live.stats();
    assert!(!stats.used_bulk_rebuild, "one row of four");
    assert_eq!(
        (stats.last_rows_touched, stats.last_buckets_touched),
        (1, 0)
    );
    assert_eq!(stats.fold_work, 0, "no bucket re-reduced");
}

#[test]
fn integers_of_any_sign_and_counters_fold() {
    let World { editor, viewer, .. } = world();
    let rows = [
        insert(&editor, "a", "us", -7),
        insert(&editor, "b", "us", 0),
        insert(&editor, "c", "eu", 12),
    ];
    let mut balances = region_board(&viewer);
    balances.poll();
    assert_eq!(balances.groups[&key("us")], fold(&[-7, 0]));
    let live = viewer.live(Labels, Pace::immediate()).unwrap();
    let mut credits = Board::new(live.grouped(Account::REGION, Account::CREDITS));
    let mut total = viewer
        .live(Labels, Pace::immediate())
        .unwrap()
        .with_fold(Account::CREDITS);
    credits.poll();
    assert!(matches!(total.poll().unwrap(), Frame::Reset(_)));
    assert_eq!(total.folded().map(|fold| fold.sum), Some(0));
    run(
        &editor,
        vec![
            DeskOp::AddAccountCredits {
                row: rows[0],
                delta: 5,
            },
            DeskOp::AddAccountCredits {
                row: rows[1],
                delta: -2,
            },
            DeskOp::AddAccountCredits {
                row: rows[2],
                delta: 9,
            },
        ],
    );
    run(
        &editor,
        vec![DeskOp::AddAccountCredits {
            row: rows[2],
            delta: -4,
        }],
    );
    credits.poll();
    assert_eq!(credits.groups[&key("us")], fold(&[5, -2]));
    assert_eq!(credits.groups[&key("eu")], fold(&[5]));
    assert!(matches!(total.poll().unwrap(), Frame::Delta(_)));
    assert_eq!(total.folded(), Some(fold(&[5, -2, 5])));
    assert_eq!(total.stats().last_buckets_touched, 0, "ungrouped");
}

#[test]
fn a_query_reading_neither_key_nor_value_still_groups_and_folds_by_them() {
    let World { editor, viewer, .. } = world();
    let row = insert(&editor, "row", "us", 3);
    insert(&editor, "peer", "us", 4);
    let live = viewer.live(Labels, Pace::immediate()).unwrap();
    let mut board = Board::new(live.grouped(Account::REGION, Account::BALANCE));
    board.poll();
    run(
        &editor,
        vec![DeskOp::SetAccountNote {
            row,
            value: text("unread"),
        }],
    );
    assert_eq!((board.wakes(), board.poll()), (0, Frame::Quiet));
    run(&editor, vec![DeskOp::SetAccountBalance { row, value: -1 }]);
    assert!(matches!(board.poll(), Frame::Delta(_)));
    assert_eq!(board.groups[&key("us")], fold(&[-1, 4]));
    run(
        &editor,
        vec![DeskOp::SetAccountRegion {
            row,
            value: key("eu"),
        }],
    );
    assert!(matches!(board.poll(), Frame::Delta(_)));
    assert_eq!(board.groups[&key("us")], fold(&[4]));
    assert_eq!(board.groups[&key("eu")], fold(&[-1]));
    assert_eq!(board.wakes(), 2);
}

#[test]
fn leaving_the_filter_and_a_delete_and_insert_in_one_commit_move_their_buckets() {
    let World { editor, viewer, .. } = world();
    let leaving = insert(&editor, "leaving", "us", 1);
    let deleted = insert(&editor, "deleted", "eu", 2);
    insert(&editor, "kept", "eu", 3);
    let mut board = region_board(&viewer);
    board.poll();
    run(
        &editor,
        vec![
            DeskOp::SetAccountOpen {
                row: leaving,
                value: 0,
            },
            DeskOp::DeleteAccount { row: deleted },
            account_op(None, "born", "apac", 9),
        ],
    );
    let Frame::Delta(changes) = board.poll() else {
        panic!("a delta")
    };
    assert_eq!(
        changes.len(),
        3,
        "us removed, eu and apac moved: {changes:?}"
    );
    assert_eq!(board.groups, regions(&viewer));
    assert!(!board.groups.contains_key(&key("us")));
    run(
        &editor,
        vec![DeskOp::SetAccountOpen {
            row: leaving,
            value: 1,
        }],
    );
    board.poll();
    assert_eq!(board.groups, regions(&viewer));
    assert_eq!(board.groups[&key("us")], fold(&[1]));
}

#[test]
fn a_refused_bucket_key_keeps_the_last_delivered_groups_until_recovery() {
    use super::super::lean_vectors::{definition, numbers};
    use super::{Line, Lines};
    use std::time::Duration;

    let World {
        editor,
        viewer,
        clock,
        ..
    } = world();
    let row = run(&editor, vec![DeskOp::InsertLine { quantity: 1 }]).lines[0];
    let grouped = || {
        viewer
            .live(Lines, Pace::immediate())
            .unwrap()
            .grouped(Line::BAND, Line::QUANTITY)
    };
    let mut live = grouped();
    assert!(
        matches!(live.poll().unwrap(), Frame::Reset(groups) if groups.get(&2) == Some(&fold(&[1])))
    );

    const MODEL: &str =
        include_str!("../../../../../proofs/lean/live_footprint/LiveFootprint.lean");
    let list = |name| numbers(definition(MODEL, name));
    let mut fresh = Some(grouped());
    let mut observed = Vec::new();
    for step in list("bandScript").chunks(2) {
        let quantity = i64::try_from(step[0]).unwrap();
        if quantity != 0 {
            run(&editor, vec![DeskOp::SetLineQuantity { row, quantity }]);
            clock.advance(Duration::from_secs(1)).unwrap();
        } else if step[1] == 0 {
            clock.advance(Duration::from_millis(1)).unwrap();
        }
        match live.poll() {
            // Band 128 is stored as an integer but cannot decode as i8.
            Err(ref err)
                if matches!(
                    worth_query_runtime::error_inner(err),
                    worth_query_runtime::ErrorInner::Declaration(inner) if matches!(
                        **inner,
                        worth_query_decl::Error::Value(worth_query_decl::lowering::ValueError::OutOfRange {
                            what: "i8"
                        })
                    )
                ) =>
            {
                assert!(fresh.as_mut().unwrap().poll().is_err());
                observed.push(3);
            }
            Ok(Frame::Pending { .. }) => observed.push(2),
            Ok(Frame::Quiet) => observed.push(0),
            Ok(Frame::Delta(changes)) => {
                let [GroupDelta::Remove { key: old }, GroupDelta::Upsert { key, aggregate }] =
                    changes.as_slice()
                else {
                    panic!("expected one bucket move, got {changes:?}")
                };
                assert_eq!(*aggregate, fold(&[quantity]));
                // A reader that failed its initial reset must recover too.
                if let Some(mut fresh) = fresh.take() {
                    assert!(matches!(fresh.poll().unwrap(), Frame::Reset(groups)
                        if groups.len() == 1 && groups.get(key) == Some(aggregate)));
                }
                observed.extend([
                    1,
                    u64::try_from(*old).unwrap(),
                    u64::try_from(*key).unwrap(),
                ]);
            }
            other => panic!("unexpected grouped poll {other:?}"),
        }
    }
    assert_eq!(observed, list("bandVector"));
}
