//! A memoized page of pairs stands until a pair, a box of one of its ends or
//! a gap it would tell of moves, however many pages the answer read.
use worth_query_host::Reading;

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
            let produce = |reads: &worth_query_host::Confined<'_, Floor>| {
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
                shop.home.produce_persisted::<Found>(&pin, asked, produce)
            } else {
                pin.produce::<Found>(asked, produce)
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
