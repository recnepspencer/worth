//! Moving one row between buckets costs the same two buckets and one row
//! at any scale, and fold work logarithmic in the rows: ten times the rows
//! never costs ten times the work.

use worth_query_host::{Frame, GroupDelta, Pace};
use worth_query_ops::OpsLiveGroupExt;

use super::{commit, fold, key, world, Board, Order, Orders, World};

/// Rows inserted per commit.
const BATCH: usize = 10_000;

/// The fold work of moving one of `rows` orders, half red and half blue,
/// from red to blue, after asserting what it told and touched.
fn move_cost(rows: usize) -> u64 {
    let World { editor, viewer, .. } = world();
    let mut moved = None;
    for start in (0..rows).step_by(BATCH) {
        let first = commit(&editor, |w| {
            let mut first = None;
            for at in start..(start + BATCH).min(rows) {
                let color = if at % 2 == 0 { "red" } else { "blue" };
                let row = w.insert(Order {
                    color: key(color),
                    amount: 1,
                })?;
                first = first.or(Some(row));
            }
            Ok(first)
        });
        moved = moved.or(first);
    }
    let live = viewer.live(Orders, Pace::immediate()).unwrap();
    let mut board = Board::new(live.grouped(Order::COLOR, Order::AMOUNT));
    assert!(matches!(board.poll(), Frame::Reset(_)));
    let half = vec![1; rows / 2];
    assert_eq!(board.groups[&key("red")], fold(&half));
    let moved = moved.unwrap();
    commit(&editor, |w| w.set(moved, Order::COLOR, key("blue")));
    let Frame::Delta(changes) = board.poll() else {
        panic!("a move is a delta")
    };
    assert_eq!(
        changes,
        vec![
            GroupDelta::Upsert {
                key: key("blue"),
                aggregate: fold(&vec![1; rows / 2 + 1])
            },
            GroupDelta::Upsert {
                key: key("red"),
                aggregate: fold(&vec![1; rows / 2 - 1])
            },
        ],
        "only its two buckets, at {rows} rows"
    );
    let stats = board.live.stats();
    assert!(!stats.used_bulk_rebuild);
    assert_eq!(
        (stats.last_rows_touched, stats.last_buckets_touched),
        (1, 2)
    );
    assert!(stats.fold_work > 0);
    stats.fold_work
}

#[test]
fn moving_one_row_touches_two_buckets_and_logarithmic_work_at_any_scale() {
    let small = move_cost(10_000);
    let large = move_cost(100_000);
    let ratio = large as f64 / small as f64;
    assert!(
        ratio < 1.5,
        "10x the rows cost {small} then {large} work units: {ratio:.2}x"
    );
}
