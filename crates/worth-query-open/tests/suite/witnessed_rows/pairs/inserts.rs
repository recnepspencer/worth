//! A join region is read by settlement, never by the transaction that writes
//! into it. When writers of different owners meet there the later one settles
//! again on the newer head: no write runs twice for it, and no pair is missed.
use super::*;
use std::sync::{mpsc, Barrier};
use std::thread;
use std::time::Duration;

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
        shop.hooks
            .runs
            .store(0, std::sync::atomic::Ordering::SeqCst);
        let start = Barrier::new(2);
        let insert = &|at: usize| {
            start.wait();
            let corner = [10.0 * round as f64, 10.0 * round as f64, apart * at as f64];
            edit(
                &writers[at],
                vec![FloorOp::InsertBlock {
                    scope_raw: Some(OWNERS[at].get()),
                    area: cube(corner, 1.0),
                    load: 1,
                    cost: 1,
                    run_hook: true,
                }],
            )
            .blocks[0]
        };
        let blocks = thread::scope(|threads| {
            let running = [0, 1].map(|at| threads.spawn(move || insert(at)));
            running.map(|thread| thread.join().unwrap())
        });
        let total = shop.hooks.runs.load(std::sync::atomic::Ordering::SeqCst) as u32;
        most = most.max(total.div_ceil(2));
        blocks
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
    assert_eq!(most, 1);
}

#[test]
fn blocks_inserted_at_once_out_of_reach_never_run_a_write_again() {
    let shop = Shop::new();
    let (rounds, most) = inserted_at_once(&shop, 5.0);
    assert_eq!(all_near(&shop.author, &rounds.concat()), BTreeSet::new());
    assert_eq!(most, 1);
}

/// While the writer's block settles again, its callback waits and the author
/// commits a block `apart` from it to the same branch. Answers how many pairs
/// the writer's block ends up in.
fn committed_while_settling_again(apart: f64) -> usize {
    let shop = Shop::new();
    let writer = shop.reader("writer", OWNER, &OWNERS[..1]);
    let who = writer.principal();
    let on_main = GrantTarget::Branch(MAIN);
    grant(&shop.home, ("writer on main", who), OWNER, on_main);
    let (reached, settling) = mpsc::channel();
    let (go_on, waiting) = mpsc::channel();
    let pause_slot = shop.runs.pause.clone();
    let author_session = shop.home.session(shop.author.principal()).unwrap();
    let mut pause = Some((reached, waiting));
    shop.hooks
        .runs
        .store(0, std::sync::atomic::Ordering::SeqCst);
    *shop.hooks.before_write.lock().unwrap() = Some(Box::new(move || {
        if let Some(pause) = pause.take() {
            // Crossed before it settles, so it must settle again.
            edit(
                &author_session,
                vec![FloorOp::InsertBlock {
                    scope_raw: Some(DENIED.get()),
                    area: cube([0.0; 3], 1.0),
                    load: 1,
                    cost: 2,
                    run_hook: false,
                }],
            );
            *pause_slot.lock().unwrap() = Some(pause);
        }
    }));
    let (block, attempts) = thread::scope(|threads| {
        let writing = threads.spawn(|| {
            let acted = writer.observe_publication(|s| {
                s.act(Edit {
                    ops: worth_query_decl::BoundedVec::new(vec![FloorOp::InsertBlock {
                        scope_raw: Some(OWNERS[0].get()),
                        area: cube([0.0; 3], 1.0),
                        load: 1,
                        cost: 1,
                        run_hook: true,
                    }])
                    .unwrap(),
                })
            });
            let (out, committed) = acted.unwrap();
            let committed = committed.unwrap();
            (out.blocks[0], committed.attempts())
        });
        settling.recv().unwrap();
        let (landed, landing) = mpsc::channel();
        let shop = &shop;
        threads.spawn(move || {
            shop.insert(&[(DENIED, cube([apart, 0.0, 0.0], 1.0))]);
            landed.send(()).unwrap();
        });
        let other = landing.recv_timeout(Duration::from_secs(20));
        // Let the writer finish either way, so that a failure cannot hang.
        go_on.send(()).unwrap();
        let wrote = writing.join().unwrap();
        other.expect("a commit waited for the callback of another");
        wrote
    });
    let runs = shop.hooks.runs.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!((runs, attempts), (1, 1));
    let (rows, _) = near(&shop.author.pin().unwrap(), block);
    rows.len()
}

#[test]
fn others_commit_to_the_branch_while_a_callback_settles_again() {
    assert_eq!(committed_while_settling_again(50.0), 1);
    // Crossed a second time, the write settles a third and still runs once.
    assert_eq!(committed_while_settling_again(0.0), 2);
}
