use super::range;
use crate::physical_runtime::record_serving::arena::{
    free_ranges::ArenaFreeRanges, ArenaEvacuationThreshold,
};
use worth_store_physical_format::ExtentArenaId;

#[test]
fn every_sparse_arena_but_the_newest_is_a_candidate_oldest_first() {
    let capacity = 1 << 20;
    let mut free = ArenaFreeRanges::new(None);
    // Arena 1 and 3 are mostly free, arena 2 mostly live, arena 4 is newest.
    free.insert(range(1, 0, 3 * capacity / 4)).unwrap();
    free.insert(range(2, 0, capacity / 8)).unwrap();
    free.insert(range(3, 0, capacity / 4)).unwrap();
    free.insert(range(3, capacity / 2, capacity / 2)).unwrap();
    free.insert(range(4, 0, capacity)).unwrap();
    let threshold = ArenaEvacuationThreshold::percent(50).unwrap();
    let arena = |id| ExtentArenaId::new(id).unwrap();
    assert_eq!(
        free.sparse_candidates(capacity, 5, threshold),
        vec![arena(1), arena(3)]
    );
    // Arena 3 is the newest published arena once the frontier is 4.
    assert_eq!(free.sparse_candidates(capacity, 4, threshold), vec![arena(1)]);
}
