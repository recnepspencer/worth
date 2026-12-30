//! A memoized page of pairs stands until a pair, a box of one of its ends or
//! a gap it would tell of moves, however many pages the answer read.
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_host::{Reading, Work};

use super::*;
use crate::suite::fixture::{observed, Memo};

/// Pairs and gaps within a quarter of the first of two blocks that far apart.
/// The first computation reads `more` empty pages of a block far from both.
fn follows_its_ends(more: u32) {
    let disk = RamDisk::new();
    let shop = Shop::on(&disk);
    let beside = |gap: f64| cube([1.0 + gap, 0.0, 0.0], 1.0);
    let blocks = [cube([0.0; 3], 1.0), beside(0.25), cube([50.0; 3], 1.0)];
    let ids = shop.insert(&blocks.map(|area| (OWNERS[0], area)));
    let more = std::cell::Cell::new(more);
    let found = |shop: &Shop, save: bool| {
        let pin = shop.author.pin().unwrap();
        let asked = Reading::for_rows(b"near", &[]).with_queries();
        let (answer, memo) = observed(&shop.home, || {
            let produce = |reads: &worth_query_host::Confined<'_, Floor>, _: &Work| {
                for page in 0..more.take() {
                    let clearance = f64::from(page) * f64::EPSILON;
                    let empty = reads.pairs_of_within::<FindNear>(ids[2], clearance)?;
                    assert!(empty.into_parts().0.is_empty());
                }
                let page = reads.pairs_of_within::<FindNear>(ids[0], 0.25)?;
                let (rows, gaps) = page.into_parts();
                Ok(rows.len() as u64 * 10 + gaps.len() as u64)
            };
            if save {
                shop.home.save::<Found>(&pin, asked, produce)
            } else {
                pin.ask_once::<Found>(asked, produce)
            }
        });
        (answer.unwrap(), memo)
    };
    assert_eq!(found(&shop, true), (10, Memo::Produced));
    drop(shop.author);
    shop.home.close().unwrap();
    drop(shop.home);
    let shop = Shop::on(&disk);
    let writes = shop.home.media_counters().writes;
    assert_eq!(found(&shop, false), (10, Memo::Reused));
    assert_eq!(shop.home.media_counters().writes, writes);
    // However many pages were read, what is kept of them is small.
    assert!(shop.home.diagnostics().reading_stats().read_units < 8);

    // No pair reads the cost of a block that is near no other.
    edit(&shop.author, |d| d.set(ids[2], Block::COST, 9));
    assert_eq!(found(&shop, false), (10, Memo::Reused));
    // Still within the pad, so the pair and its value stay as they were.
    let before = near(&shop.author.pin().unwrap(), ids[0]);
    edit(&shop.author, |d| d.set(ids[1], Block::AREA, beside(0.4)));
    assert_eq!(near(&shop.author.pin().unwrap(), ids[0]), before);
    assert_eq!(found(&shop, false), (0, Memo::Produced));
    // An undecided pair is a gap of the page, not a row of it.
    edit(&shop.author, |d| d.set(ids[1], Block::LOAD, -1));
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
    let calls = std::cell::Cell::new(0);
    let read = || {
        let pin = shop.author.pin().unwrap();
        [ids[0], ids[1]].map(|end| {
            let bytes = end.id().to_le_bytes();
            pin.ask_once::<Found>(Reading::for_rows(&bytes, &[]).with_queries(), |reads, _| {
                calls.set(calls.get() + 1);
                let (rows, gaps) = reads.pairs_of::<FindNear>(end)?.into_parts();
                Ok(10 * rows.len() as u64 + gaps.len() as u64)
            })
            .unwrap()
        })
    };
    assert_eq!(read(), [10, 10]);
    assert_eq!(calls.take(), 2);
    let stats = || shop.home.diagnostics().reading_stats();
    let before = stats();
    edit(&shop.author, |d| d.set(ids[3], Block::LOAD, -1));
    assert_eq!(read(), [10, 10]);
    let after = stats();
    assert_eq!(calls.take(), 0);
    assert_eq!(
        (after.marked, after.compared),
        (before.marked, before.compared)
    );
    edit(&shop.author, |d| d.set(ids[1], Block::LOAD, -1));
    assert_eq!(read(), [1, 1]);
    assert_eq!(calls.take(), 2);
    shop.place(ids[1], far);
    assert_eq!(read(), [0, 2]);
    assert_eq!(calls.take(), 2);
}

#[test]
fn a_new_partner_outside_clearance_still_supplies_a_box_for_later_moves() {
    let shop = Shop::new();
    let first = shop.insert(&[(OWNERS[0], cube([0.0; 3], 1.0))])[0];
    let count = || {
        let pin = shop.author.pin().unwrap();
        pin.ask_once::<Found>(
            Reading::for_rows(b"tight", &[]).with_queries(),
            |reads, _| {
                Ok(reads
                    .pairs_of_within::<FindNear>(first, 0.1)?
                    .complete()
                    .unwrap()
                    .len() as u64)
            },
        )
        .unwrap()
    };
    assert_eq!(count(), 0);
    let next = shop.insert(&[(OWNERS[0], cube([1.3, 0.0, 0.0], 1.0))])[0];
    assert_eq!(count(), 0);
    shop.place(next, cube([1.0, 0.0, 0.0], 1.0));
    assert_eq!(count(), 1);
}

#[test]
fn a_hidden_partner_and_its_gap_are_absent_until_the_witness_is_disclosed() {
    let shop = Shop::new();
    let reader = shop.reader("customer", &[Ability::Read], &OWNERS);
    let here = cube([0.0; 3], 1.0);
    let first = shop.insert(&[(OWNERS[0], here)])[0];
    let calls = std::cell::Cell::new(0);
    let read = || {
        let pin = reader.pin().unwrap();
        let (rows, gaps) = near(&pin, first);
        let answer = pin
            .ask_once::<Found>(
                Reading::for_rows(b"visible", &[]).with_queries(),
                |reads, _| {
                    calls.set(calls.get() + 1);
                    let (rows, gaps) = reads.pairs_of::<FindNear>(first)?.into_parts();
                    Ok(10 * rows.len() as u64 + gaps.len() as u64)
                },
            )
            .unwrap();
        assert_eq!(answer, 10 * rows.len() as u64 + gaps.len() as u64);
        (answer, calls.take())
    };
    assert_eq!(read(), (0, 1));
    let hidden = shop.insert(&[(DENIED, here)])[0];
    assert_eq!(read(), (0, 0));
    edit(&shop.author, |d| d.set(hidden, Block::LOAD, -1));
    assert_eq!(read(), (0, 0));
    edit(&shop.author, |d| d.move_scope(hidden, OWNERS[1]));
    assert_eq!(read(), (1, 1));
    edit(&shop.author, |d| d.set(hidden, Block::LOAD, 1));
    assert_eq!(read(), (10, 1));
    edit(&shop.author, |d| d.move_scope(hidden, DENIED));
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
        let answer = pin
            .ask_once::<Found>(
                Reading::for_rows(b"count", &[]).with_queries(),
                |reads, _| Ok(reads.pairs_of::<FindNear>(first)?.complete().unwrap().len() as u64),
            )
            .unwrap();
        (answer, pin.rows_projected())
    };
    assert_eq!(read().0, 1);
    let clean = read();
    shop.insert(&[(DENIED, here)]);
    assert_eq!(read(), clean);
}
