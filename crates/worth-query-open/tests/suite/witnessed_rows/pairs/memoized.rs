//! A memoized page of pairs stands until a pair, a box of one of its ends or
//! a gap it would tell of moves, however many pages the answer read.
use super::*;
use crate::suite::fixture::{observed, Memo};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_ops::PinnedSnapshotOpsExt;

/// Pairs and gaps within a quarter of the first of two blocks that far apart.
/// Each computation reads `more` empty pages of a block far from both first.
fn follows_its_ends(more: u32) {
    let disk = RamDisk::new();
    let shop = Shop::on(&disk);
    let beside = |gap: f64| cube([1.0 + gap, 0.0, 0.0], 1.0);
    let blocks = [cube([0.0; 3], 1.0), beside(0.25), cube([50.0; 3], 1.0)];
    let ids = shop.insert(&blocks.map(|area| (OWNERS[0], area)));
    let asked = Finding {
        empty: Some(ids[2]),
        pages: more,
        ..Finding::of(ids[0], Some(0.25))
    };
    let found = |shop: &Shop, save: bool| {
        let pin = shop.author.pin().unwrap();
        let asked = asked.clone();
        let (answer, memo) = observed(&shop.home, || {
            if save {
                shop.home.save::<Found>(&pin, asked)
            } else {
                pin.once::<Found>(asked)
            }
        });
        (answer.unwrap(), memo)
    };
    assert_eq!(found(&shop, true), (10, Memo::Produced));
    drop(shop.author);
    shop.home.close().unwrap();
    drop(shop.home);
    let shop = Shop::on(&disk);
    let writes = worth_query_ops::OpsHome::new(&shop.home)
        .media_counters()
        .writes;
    assert_eq!(found(&shop, false), (10, Memo::Reused));
    assert_eq!(
        worth_query_ops::OpsHome::new(&shop.home)
            .media_counters()
            .writes,
        writes
    );
    // However many pages were read, what is kept of them is small.
    assert!(
        worth_query_ops::OpsHome::new(&shop.home)
            .diagnostics()
            .reading_stats()
            .read_units
            < 8
    );

    // No pair reads the cost of a block that is near no other.
    edit(
        &shop.author,
        vec![FloorOp::SetCost {
            block: ids[2],
            cost: 9,
        }],
    );
    assert_eq!(found(&shop, false), (10, Memo::Reused));
    // Still within the pad, so the pair and its value stay as they were.
    let before = near(&shop.author.pin().unwrap(), ids[0]);
    edit(
        &shop.author,
        vec![FloorOp::SetArea {
            block: ids[1],
            area: beside(0.4),
        }],
    );
    assert_eq!(near(&shop.author.pin().unwrap(), ids[0]), before);
    assert_eq!(found(&shop, false), (0, Memo::Produced));
    // An undecided pair is a gap of the page, not a row of it.
    edit(
        &shop.author,
        vec![FloorOp::SetLoad {
            block: ids[1],
            load: -1,
        }],
    );
    assert_eq!(found(&shop, false), (1, Memo::Produced));
}

#[test]
fn a_memoized_clearance_follows_the_boxes_and_gaps_of_its_pairs() {
    follows_its_ends(0);
}

#[test]
fn an_answer_of_too_many_pages_still_follows_every_box_and_gap() {
    follows_its_ends(65_536);
}

#[test]
fn pair_pages_stay_clean_across_other_endpoints_and_follow_both_sides() {
    let shop = Shop::new();
    let here = cube([0.0; 3], 1.0);
    let far = cube([50.0; 3], 1.0);
    let ids = shop.insert(&[here, here, far, far].map(|area| (OWNERS[0], area)));
    let read = || {
        let pin = shop.author.pin().unwrap();
        let ends =
            || [ids[0], ids[1]].map(|end| pin.once::<Found>(Finding::of(end, None)).unwrap());
        runs::<_, Found, _>(&shop.home, &pin, ends)
    };
    assert_eq!(read(), ([10, 10], 2));
    let stats = || {
        worth_query_ops::OpsHome::new(&shop.home)
            .diagnostics()
            .reading_stats()
    };
    let before = stats();
    edit(
        &shop.author,
        vec![FloorOp::SetLoad {
            block: ids[3],
            load: -1,
        }],
    );
    assert_eq!(read(), ([10, 10], 0));
    let after = stats();
    assert_eq!(
        (after.marked, after.compared),
        (before.marked, before.compared)
    );
    edit(
        &shop.author,
        vec![FloorOp::SetLoad {
            block: ids[1],
            load: -1,
        }],
    );
    assert_eq!(read(), ([1, 1], 2));
    shop.place(ids[1], far);
    assert_eq!(read(), ([0, 2], 2));
}

#[test]
fn a_new_partner_outside_clearance_still_supplies_a_box_for_later_moves() {
    let shop = Shop::new();
    let first = shop.insert(&[(OWNERS[0], cube([0.0; 3], 1.0))])[0];
    let count = || {
        let pin = shop.author.pin().unwrap();
        pin.once::<Found>(Finding::of(first, Some(0.1))).unwrap()
    };
    assert_eq!(count(), 0);
    let next = shop.insert(&[(OWNERS[0], cube([1.3, 0.0, 0.0], 1.0))])[0];
    assert_eq!(count(), 0);
    shop.place(next, cube([1.0, 0.0, 0.0], 1.0));
    assert_eq!(count(), 10);
}

#[test]
fn a_hidden_partner_and_its_gap_are_absent_until_the_witness_is_disclosed() {
    let shop = Shop::new();
    let reader = shop.reader("customer", &[Ability::Read], &OWNERS);
    let here = cube([0.0; 3], 1.0);
    let first = shop.insert(&[(OWNERS[0], here)])[0];
    let read = || {
        let pin = reader.pin().unwrap();
        let (rows, gaps) = near(&pin, first);
        let ask = || pin.once::<Found>(Finding::of(first, None)).unwrap();
        let (answer, ran) = runs::<_, Found, _>(&shop.home, &pin, ask);
        assert_eq!(answer, 10 * rows.len() as u64 + gaps.len() as u64);
        (answer, ran)
    };
    assert_eq!(read(), (0, 1));
    let hidden = shop.insert(&[(DENIED, here)])[0];
    assert_eq!(read(), (0, 0));
    edit(
        &shop.author,
        vec![FloorOp::SetLoad {
            block: hidden,
            load: -1,
        }],
    );
    assert_eq!(read(), (0, 0));
    edit(
        &shop.author,
        vec![FloorOp::MoveBlockScope {
            block: hidden,
            scope_raw: OWNERS[1].get(),
        }],
    );
    assert_eq!(read(), (1, 1));
    edit(
        &shop.author,
        vec![FloorOp::SetLoad {
            block: hidden,
            load: 1,
        }],
    );
    assert_eq!(read(), (10, 1));
    edit(
        &shop.author,
        vec![FloorOp::MoveBlockScope {
            block: hidden,
            scope_raw: DENIED.get(),
        }],
    );
    assert_eq!(read().0, 0);
}

#[test]
fn a_hidden_join_cannot_be_detected_by_counting_disclosed_rows_on_a_hit() {
    let shop = Shop::new();
    let reader = shop.reader("customer", &[Ability::Read], &OWNERS);
    let here = cube([0.0; 3], 1.0);
    let first = shop.insert(&[(OWNERS[0], here); 2])[0];
    let read = || {
        let pin = reader.pin().unwrap();
        let answer = pin.once::<Found>(Finding::of(first, None)).unwrap();
        (answer, pin.rows_projected())
    };
    assert_eq!(read().0, 10);
    let clean = read();
    shop.insert(&[(DENIED, here)]);
    assert_eq!(read(), clean);
}
