use worth_exec::DensityAdaptive;

#[test]
fn a_batch_is_applied_one_by_one_only_while_sparse() {
    for total in [0_usize, 1, 3, 4, 7, 8, 100, 16_383, 16_384, 16_388, 1 << 20] {
        for edits in [0_usize, 1, 2, 24, 25, 26, 4095, 4096, 4097] {
            let sparse = edits * 4 <= total && edits <= 4096;
            assert_eq!(
                edits <= DensityAdaptive::budget(total),
                sparse,
                "{edits} edits over {total} partitions"
            );
        }
    }
    assert_eq!(
        DensityAdaptive::budget(0),
        0,
        "an empty tree always rebuilds"
    );
}
