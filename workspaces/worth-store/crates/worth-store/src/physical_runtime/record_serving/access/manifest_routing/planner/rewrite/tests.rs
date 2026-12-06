use super::level_blocks;

#[test]
fn a_level_that_fits_one_block_moves_into_it_without_a_copy() {
    let items: Vec<u64> = (1..=4).collect();
    let buffer = items.as_ptr();
    let blocks = level_blocks(items, 4);
    assert_eq!(blocks, vec![vec![1, 2, 3, 4]]);
    assert_eq!(blocks[0].as_ptr(), buffer);
}

#[test]
fn a_level_over_capacity_splits_into_ordered_capacity_runs() {
    let blocks = level_blocks((1..=9).collect::<Vec<u64>>(), 4);
    assert_eq!(blocks, vec![vec![1, 2, 3, 4], vec![5, 6, 7, 8], vec![9]]);
}

#[test]
fn an_empty_level_writes_no_block() {
    assert!(level_blocks(Vec::<u64>::new(), 4).is_empty());
}
