//! 32-way radix geometry: exact addressing, bounded path copies, and
//! sequence equivalence across page and branch boundaries.
use super::fanout::{branch_index, height_for_pages, pages_below, span, BRANCH_LEN};
use super::*;

const BOUNDARIES: [usize; 9] = [0, 31, 32, 1_023, 1_024, 1_025, 32_767, 32_768, 40_000];

fn path_copy_bytes(height: usize) -> u64 {
    let node = std::mem::size_of::<ColumnNode<u64>>() as u64;
    let branch = node + ColumnNode::<u64>::array_bytes(false).unwrap();
    let page = node + ColumnNode::<u64>::array_bytes(true).unwrap();
    height as u64 * branch + page
}

#[test]
fn branch_digits_reconstruct_every_page_ordinal_exactly_once() {
    for height in 0..=2 {
        let mut seen = vec![false; pages_below(height)];
        for page in 0..pages_below(height) {
            let index = page * PAGE_LEN + PAGE_LEN - 1;
            let ordinal = (1..=height)
                .map(|level| branch_index(index, level) * pages_below(level - 1))
                .sum::<usize>();
            assert_eq!(ordinal, page, "height {height} page {page}");
            assert!(!std::mem::replace(&mut seen[ordinal], true));
            assert!((1..=height).all(|level| branch_index(index, level) < BRANCH_LEN));
        }
        assert!(seen.into_iter().all(|hit| hit));
    }
    assert_eq!(span(2), PAGE_LEN * BRANCH_LEN * BRANCH_LEN);
    assert_eq!(pages_below(usize::MAX), usize::MAX);
}

/// Replays `fanout_fixture_heights` and `mutant_binary_path_grows_with_rows`
/// from `specs/lean/shared_column_fanout` on the real geometry.
#[test]
fn geometry_reproduces_the_lean_model_vectors() {
    for pages in [47, 469, 938, 1_024] {
        assert_eq!(height_for_pages(pages), 2, "{pages} pages");
    }
    assert_eq!(height_for_pages(1_025), 3);
    let binary_height = |pages: usize| pages.next_power_of_two().trailing_zeros() as usize;
    assert_eq!((binary_height(47) + 1, binary_height(469) + 1), (7, 10));
    // `branch_index` is the base-32 digit of the page ordinal (`branchIndex_eq_digit`).
    for (index, height) in [
        (0, 1),
        (32 * 31, 1),
        (32 * 32, 1),
        (32 * 1_000, 2),
        (40_000, 2),
    ] {
        let digit = index / PAGE_LEN / pages_below(height - 1) % BRANCH_LEN;
        assert_eq!(branch_index(index, height), digit);
    }
}

#[test]
fn height_is_the_least_root_that_addresses_all_pages() {
    for pages in [1, 2, 31, 32, 33, 1_023, 1_024, 1_025, 40_000] {
        let height = height_for_pages(pages);
        assert!(pages_below(height) >= pages);
        assert!(height == 0 || pages_below(height - 1) < pages);
    }
}

#[test]
fn first_write_detaches_one_path_whose_length_is_independent_of_row_count() {
    // 47, 469 and 938 pages all sit under a height-2 root: three path nodes.
    for len in [1_500_u64, 15_000, 30_000] {
        let original: SharedColumn<u64> = (0..len).collect();
        assert_eq!(original.height, 2, "{len} rows");
        let mut changed = original.clone();
        let index = len as usize - 1;
        assert_eq!(
            changed.copy_value_from(index, &original, 0),
            path_copy_bytes(2)
        );
        assert_eq!(changed.copy_value_from(index - 1, &original, 1), 0);
        assert_eq!(changed[index], 0);
        assert_eq!(original[index], len - 1);
        assert_eq!(original.lookup_work_bound(), 3);
    }
}

#[test]
fn appends_grow_the_root_only_at_fanout_boundaries() {
    let mut column = SharedColumn::<u64>::default();
    let mut heights = Vec::new();
    for value in 0..(span(1) + PAGE_LEN + 1) as u64 {
        column.push(value);
        if heights.last() != Some(&column.height) {
            heights.push(column.height);
            assert_eq!(column.len(), [1, PAGE_LEN + 1, span(1) + 1][column.height]);
        }
    }
    assert_eq!(heights, [0, 1, 2]);
    let root = column.root.as_ref().unwrap();
    assert_eq!(root.page_count, column.len().div_ceil(PAGE_LEN));
    assert_eq!(root.value_count, column.len());
}

#[test]
fn dense_bootstrap_matches_appended_shape_and_sequence() {
    for len in [0, 1, 32, 33, 1_024, 1_025, span(2) + 1] {
        let dense: SharedColumn<usize> = (0..len).collect::<Vec<_>>().into();
        let pushed: SharedColumn<usize> = (0..len).collect();
        assert_eq!(dense.height, pushed.height, "{len}");
        assert_eq!(dense.to_vec(), pushed.to_vec());
        assert_eq!(dense.allocation_bytes(), pushed.allocation_bytes());
        let counts = |column: &SharedColumn<usize>| {
            column
                .root
                .as_ref()
                .map(|root| (root.node_count, root.page_count, root.value_count))
        };
        assert_eq!(counts(&dense), counts(&pushed));
    }
}

#[test]
fn sparse_and_dense_edits_match_flat_sequence_and_report_exact_changes() {
    let len = 40_001;
    for sparse in [false, true] {
        let original: SharedColumn<u64> = if sparse {
            SharedColumn::with_default(len, 7)
        } else {
            (0..len as u64).collect()
        };
        let mut flat = original.to_vec();
        let mut changed = original.clone();
        for index in BOUNDARIES {
            changed.set(index, index as u64 + 100_000);
            flat[index] = index as u64 + 100_000;
        }
        changed.push(9);
        flat.push(9);
        assert_eq!(changed.to_vec(), flat);
        let mut reversed = flat.clone();
        reversed.reverse();
        assert_eq!(changed.iter().rev().copied().collect::<Vec<_>>(), reversed);
        assert!(BOUNDARIES
            .iter()
            .all(|&index| changed.get(index) == flat.get(index)));
        let mut reported = Vec::new();
        changed.visit_changed_values(&original, &mut |index, new, old| {
            reported.push((index, new.copied(), old.copied()));
        });
        let mut expected = BOUNDARIES
            .iter()
            .map(|&index| (index, Some(flat[index]), Some(original[index])))
            .collect::<Vec<_>>();
        expected.push((len, Some(9), None));
        assert_eq!(reported, expected, "sparse={sparse}");
        assert_eq!(original.to_vec().len(), len);
    }
}

#[test]
fn differing_root_heights_preserve_value_and_allocation_deltas() {
    use crate::storage::substrate::{
        visit_inline_value, visit_new_inline_value, StorageAllocationObservation,
        StorageAllocationVisitor,
    };
    use std::collections::BTreeSet;

    #[derive(Default)]
    struct Owners(BTreeSet<u64>);
    impl StorageAllocationVisitor for Owners {
        fn visit(&mut self, allocation: StorageAllocationObservation) -> bool {
            self.0.insert(allocation.id)
        }
    }

    for len in [PAGE_LEN, span(1)] {
        let original: SharedColumn<u64> = (0..len as u64).collect();
        let mut extended = original.clone();
        extended.push(3);
        extended.set(0, 9);

        for (current, previous) in [(&extended, &original), (&original, &extended)] {
            let mut actual = Vec::new();
            current.visit_changed_values(previous, &mut |index, new, old| {
                actual.push((index, new.copied(), old.copied()));
            });
            assert_eq!(
                actual,
                [0, len].map(|index| (
                    index,
                    current.get(index).copied(),
                    previous.get(index).copied()
                ))
            );

            let owners = |column: &SharedColumn<u64>| {
                let mut ids = Owners::default();
                column.visit_allocations(false, &mut ids, &mut visit_inline_value);
                ids.0
            };
            let expected: BTreeSet<_> = owners(current)
                .difference(&owners(previous))
                .copied()
                .collect();
            let mut all_backing = Owners::default();
            current.visit_new_allocations(previous, &mut all_backing, &mut visit_new_inline_value);
            assert_eq!(all_backing.0, expected);
            let mut nodes = Owners::default();
            current.visit_new_node_allocations(previous, &mut nodes);
            assert_eq!(nodes.0, expected);
        }
    }
}

#[test]
fn append_reuses_an_exact_source_column_and_refuses_an_unselected_change() {
    for len in [
        1,
        PAGE_LEN - 1,
        PAGE_LEN,
        PAGE_LEN + 1,
        span(1),
        span(1) + 1,
    ] {
        let previous: SharedColumn<u64> = (0..len as u64).collect();
        let mut appended = previous.clone();
        appended.push(100_000);

        let mut selected = previous.clone();
        assert_eq!(selected.copy_value_from(len, &appended, len), 0);
        assert_eq!(selected.to_vec(), appended.to_vec());
        assert_eq!(
            selected.root.as_ref().unwrap().id(),
            appended.root.as_ref().unwrap().id()
        );

        for unrelated in [0, len - 1] {
            let mut source = appended.clone();
            source.set(unrelated, 200_000);
            let mut selected = previous.clone();
            selected.copy_value_from(len, &source, len);
            assert_eq!(selected.to_vec(), appended.to_vec());
            assert_ne!(
                selected.root.as_ref().unwrap().id(),
                source.root.as_ref().unwrap().id()
            );
        }
    }
}
