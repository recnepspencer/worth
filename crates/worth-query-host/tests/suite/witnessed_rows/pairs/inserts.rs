//! A join region is read by settlement, never by the transaction that writes
//! into it. Writers of different owners who meet there settle again on the
//! newer head: neither is refused or told, and no pair is missed.
use super::*;
use std::sync::Barrier;
use std::thread;

const ROUNDS: usize = 40;

/// Inserts one block per writer and round, both at once, `apart` from each
/// other. Answers the blocks by round, with the most often a write ran.
fn inserted_at_once(shop: &Shop, apart: f64) -> (Vec<[EntityRef<Block>; 2]>, u32) {
    let writers = [0, 1].map(|at| {
        let name = format!("writer {at}");
        let session = shop.reader(&name, OWNER, &OWNERS[at..=at]);
        let label = format!("{name} on main");
        let who = session.principal();
        grant(&shop.home, (&label, who), OWNER, GrantTarget::Branch(MAIN));
        session
    });
    let mut most = 0;
    let rounds = (0..ROUNDS).map(|round| {
        let start = Barrier::new(2);
        let insert = &|at: usize| {
            start.wait();
            let mut runs = 0;
            let corner = [10.0 * round as f64, 10.0 * round as f64, apart * at as f64];
            let block = edit(&writers[at], |d| {
                runs += 1;
                d.in_scope(OWNERS[at]).insert(Block {
                    area: cube(corner, 1.0),
                    load: 1,
                    cost: 1,
                })
            });
            (block, runs)
        };
        let blocks = thread::scope(|threads| {
            let running = [0, 1].map(|at| threads.spawn(move || insert(at)));
            running.map(|thread| thread.join().unwrap())
        });
        blocks.map(|(block, runs)| {
            most = most.max(runs);
            block
        })
    });
    (rounds.collect(), most)
}

#[test]
fn overlapping_blocks_inserted_at_once_both_land_and_always_pair() {
    let shop = Shop::new();
    let (rounds, most) = inserted_at_once(&shop, 0.0);
    let pairs: BTreeSet<_> = rounds
        .iter()
        .map(|[a, b]| (a.id().min(b.id()), a.id().max(b.id())))
        .collect();
    assert_eq!(all_near(&shop.author, &rounds.concat()), pairs);
    // One other commit can cross a region once.
    assert!(most <= 2, "a write ran {most} times");
}

#[test]
fn blocks_inserted_at_once_out_of_reach_never_run_a_write_again() {
    let shop = Shop::new();
    let (rounds, most) = inserted_at_once(&shop, 5.0);
    assert_eq!(all_near(&shop.author, &rounds.concat()), BTreeSet::new());
    assert_eq!(most, 1);
}
