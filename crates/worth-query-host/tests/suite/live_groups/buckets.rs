//! How rows move between buckets: a move tells its two buckets alone, a
//! bucket left empty is removed and re-enters when a row joins it, an edit
//! keeping a row's bucket and value touches nothing, every integer folds
//! whatever its sign, counters fold their totals, and a query need read
//! neither the key nor the value it is grouped and folded by.

use worth_query_host::{Frame, GroupDelta, Pace};

use super::super::fixture::text;
use super::{
    commit, fold, insert, key, region_board, regions, set, world, Account, Board, Labels, World,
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
    set(&editor, moved, Account::REGION, key("blue"));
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
    set(&editor, only, Account::REGION, key("eu"));
    let Frame::Delta(changes) = board.poll() else {
        panic!("a move is a delta")
    };
    assert!(changes.contains(&GroupDelta::Remove { key: key("us") }));
    assert!(!board.groups.contains_key(&key("us")));
    set(&editor, other, Account::REGION, key("us"));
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
    set(&editor, row, Account::OPEN, 2);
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
    let mut credits = Board::new(live.group_by(Account::REGION).fold(Account::CREDITS));
    let mut total = viewer
        .live(Labels, Pace::immediate())
        .unwrap()
        .fold(Account::CREDITS);
    credits.poll();
    assert!(matches!(total.poll().unwrap(), Frame::Reset(_)));
    assert_eq!(total.folded().map(|fold| fold.sum), Some(0));
    commit(&editor, |w| {
        w.add(rows[0], Account::CREDITS, 5)?;
        w.add(rows[1], Account::CREDITS, -2)?;
        w.add(rows[2], Account::CREDITS, 9)
    });
    commit(&editor, |w| w.add(rows[2], Account::CREDITS, -4));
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
    let mut board = Board::new(live.group_by(Account::REGION).fold(Account::BALANCE));
    board.poll();
    set(&editor, row, Account::NOTE, text("unread"));
    assert_eq!((board.wakes(), board.poll()), (0, Frame::Quiet));
    set(&editor, row, Account::BALANCE, -1);
    assert!(matches!(board.poll(), Frame::Delta(_)));
    assert_eq!(board.groups[&key("us")], fold(&[-1, 4]));
    set(&editor, row, Account::REGION, key("eu"));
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
    commit(&editor, |w| {
        w.set(leaving, Account::OPEN, 0)?;
        w.delete(deleted)?;
        w.insert(super::account("born", "apac", 9))
    });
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
    set(&editor, leaving, Account::OPEN, 1);
    board.poll();
    assert_eq!(board.groups, regions(&viewer));
    assert_eq!(board.groups[&key("us")], fold(&[1]));
}

#[test]
fn a_refused_bucket_key_keeps_the_last_delivered_groups_until_recovery() {
    use super::{Line, Lines};
    use std::time::Duration;

    let World {
        editor,
        viewer,
        clock,
        ..
    } = world();
    let row = commit(&editor, |w| {
        w.insert(Line {
            quantity: 1,
            band: 0,
        })
    });
    let mut live = viewer
        .live(Lines, Pace::immediate())
        .unwrap()
        .group_by(Line::BAND)
        .fold(Line::QUANTITY);
    assert!(
        matches!(live.poll().unwrap(), Frame::Reset(groups) if groups.get(&2) == Some(&fold(&[1])))
    );

    // The derived band 128 is stored as an integer but cannot decode as i8.
    commit(&editor, |w| w.set(row, Line::QUANTITY, 127));
    let error = live.poll().unwrap_err();
    assert!(matches!(error, worth_query_host::Error::Declaration(inner)
        if matches!(*inner, worth_query_decl::Error::Value(worth_query_decl::ValueError::OutOfRange { what: "i8" }))));
    assert!(matches!(live.poll().unwrap(), Frame::Pending { .. }));
    clock.advance(Duration::from_millis(1)).unwrap();
    assert!(live.poll().is_err());

    let mut fresh = viewer
        .live(Lines, Pace::immediate())
        .unwrap()
        .group_by(Line::BAND)
        .fold(Line::QUANTITY);
    assert!(fresh.poll().is_err());
    commit(&editor, |w| w.set(row, Line::QUANTITY, 2));
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(
        matches!(fresh.poll().unwrap(), Frame::Reset(groups) if groups.len() == 1 && groups.get(&3) == Some(&fold(&[2])))
    );
    let Frame::Delta(changes) = live.poll().unwrap() else {
        panic!("the move is still owed")
    };
    assert_eq!(
        changes,
        vec![
            GroupDelta::Remove { key: 2 },
            GroupDelta::Upsert {
                key: 3,
                aggregate: fold(&[2])
            },
        ]
    );
    assert!(matches!(live.poll().unwrap(), Frame::Quiet));
}
