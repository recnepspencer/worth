//! The rows equal an all-pairs loop at every size, and a commit runs the
//! callback for exactly the pairs it gained or changed.
use super::*;

fn owner(at: usize) -> ScopeKey {
    [OWNERS[0], OWNERS[1], OWNERS[2], APART][at % 4]
}

/// `count` scattered blocks, the second standing where the first does.
fn scattered(count: usize) -> Vec<(ScopeKey, SpatialBox<3>)> {
    let mut scatter = Scatter(count as u64);
    let mut blocks: Vec<_> = (0..count).map(|at| (owner(at), scatter.cube())).collect();
    blocks[1].1 = blocks[0].1;
    blocks
}

fn of(pairs: &BTreeSet<Pair>, block: EntityRef<Block>) -> BTreeSet<Pair> {
    let mut found = pairs.clone();
    found.retain(|(left, right)| [left, right].contains(&&block.id()));
    found
}

#[test]
fn every_size_settles_the_pairs_of_an_all_pairs_loop() {
    for count in [2, 31, 32, 33, 200] {
        let shop = Shop::new();
        let blocks = scattered(count);
        let ids = shop.insert(&blocks);
        let placed: Vec<_> = ids
            .iter()
            .copied()
            .zip(blocks.iter().map(|b| b.1))
            .collect();
        let pairs = expected(&placed);
        assert!(!pairs.is_empty());
        assert_eq!(all_near(&shop.author, &ids), pairs, "{count} blocks");
        let once: Vec<_> = pairs.into_iter().collect();
        assert_eq!(shop.runs.take(), (once.clone(), once), "{count} blocks");
    }
}

#[test]
fn a_move_runs_only_the_pairs_it_gains_or_changes() {
    let shop = Shop::new();
    let blocks = scattered(200);
    let ids = shop.insert(&blocks);
    let mut placed: Vec<_> = ids
        .iter()
        .copied()
        .zip(blocks.iter().map(|b| b.1))
        .collect();
    let mut scatter = Scatter(77);
    let mut lost = 0;
    for round in 0..12 {
        let at = scatter.below(200) as usize;
        let (block, old) = placed[at];
        let before = of(&expected(&placed), block);
        // Even rounds nudge the block, so it keeps some of its pairs.
        let area = match round % 2 {
            0 => cube(old.min().map(|min| min + 1.0), 2.0),
            _ => scatter.cube(),
        };
        placed[at].1 = area;
        let stats = worth_query_ops::OpsHome::new(&shop.home)
            .diagnostics()
            .pair_stats::<FindNear>();
        shop.runs.take();
        shop.place(block, area);
        let after = of(&expected(&placed), block);
        let ran: Vec<_> = after.iter().copied().collect();
        assert_eq!(shop.runs.take().0, ran, "round {round}");
        let now = worth_query_ops::OpsHome::new(&shop.home)
            .diagnostics()
            .pair_stats::<FindNear>();
        assert_eq!(now.executions - stats.executions, ran.len() as u64);
        let gone = before.difference(&after).count();
        assert_eq!(now.retracted - stats.retracted, gone as u64);
        lost += gone;
        let page: BTreeSet<_> = near(&shop.author.pin().unwrap(), block)
            .0
            .into_keys()
            .collect();
        assert_eq!(page, after);
    }
    assert!(lost > 0, "some round must lose a pair");
    assert_eq!(all_near(&shop.author, &ids), expected(&placed));
}

#[test]
fn a_block_entering_an_empty_region_runs_one_pair_and_reading_it_runs_none() {
    for moved in [0, 1] {
        let shop = Shop::new();
        let still = cube([0.0; 3], 1.0);
        let ids = shop.insert(&[(OWNERS[0], still), (OWNERS[1], cube([50.0; 3], 1.0))]);
        shop.place(ids[1 - moved], cube([100.0; 3], 1.0));
        shop.place(ids[moved], cube([0.0; 3], 1.0));
        assert_eq!(shop.runs.take(), (vec![], vec![]));
        shop.place(ids[1 - moved], still);
        let pair = (ids[0].id().min(ids[1].id()), ids[0].id().max(ids[1].id()));
        assert_eq!(shop.runs.take(), (vec![pair], vec![pair]));
        let settled = worth_query_ops::OpsHome::new(&shop.home)
            .diagnostics()
            .pair_stats::<FindNear>();
        assert_eq!(all_near(&shop.author, &ids), BTreeSet::from([pair]));
        assert_eq!(shop.runs.take(), (vec![], vec![]));
        assert_eq!(
            worth_query_ops::OpsHome::new(&shop.home)
                .diagnostics()
                .pair_stats::<FindNear>(),
            settled
        );
    }
}

#[test]
fn a_deleted_block_takes_its_pairs_without_running_one() {
    let shop = Shop::new();
    let ids = shop.insert(&[OWNERS[0], OWNERS[1], OWNERS[2]].map(|o| (o, cube([0.0; 3], 1.0))));
    assert_eq!(shop.runs.take().0.len(), 3);
    edit(&shop.author, vec![FloorOp::DeleteBlock { block: ids[1] }]);
    assert_eq!(shop.runs.take(), (vec![], vec![]));
    let kept = [ids[0], ids[2]];
    assert_eq!(all_near(&shop.author, &kept).len(), 1);
    assert_eq!(near(&shop.author.pin().unwrap(), ids[1]).0.len(), 0);
}
