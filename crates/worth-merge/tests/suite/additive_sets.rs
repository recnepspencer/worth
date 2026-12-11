//! Add-wins observed-remove sets: adds either side made stand, removals of
//! adds the base held are never resurrected, and the merge is a
//! commutative, associative, idempotent function of three canonical sets.
use std::collections::BTreeSet;

use proptest::prelude::*;
use worth_merge::{reconcile_additive_set, SetEntry};

fn set(entries: &[(u64, u64)]) -> Vec<SetEntry> {
    entries
        .iter()
        .map(|&(member, tag)| SetEntry { member, tag })
        .collect()
}

fn merged(base: &[SetEntry], target: &[SetEntry], source: &[SetEntry]) -> Vec<SetEntry> {
    reconcile_additive_set(&base.to_vec(), &target.to_vec(), &source.to_vec())
        .expect("the fixtures list their adds ascending")
}

fn members(entries: &[SetEntry]) -> BTreeSet<u64> {
    entries.iter().map(|entry| entry.member).collect()
}

#[test]
fn adds_from_both_sides_land_in_one_ascending_listing() {
    let base = set(&[(1, 1)]);
    let target = set(&[(1, 1), (4, 7)]);
    let source = set(&[(1, 1), (2, 3)]);
    assert_eq!(
        merged(&base, &target, &source),
        set(&[(1, 1), (2, 3), (4, 7)])
    );
}

#[test]
fn a_removal_on_one_side_is_never_resurrected() {
    let base = set(&[(1, 1), (2, 2)]);
    let target = set(&[(2, 2)]);
    assert_eq!(merged(&base, &target, &base), set(&[(2, 2)]));
    assert_eq!(merged(&base, &base, &target), set(&[(2, 2)]));
}

#[test]
fn a_re_add_beats_a_concurrent_remove_of_the_same_member() {
    // The target removed member 5 then re-added it under a fresh tag; the
    // source removed member 5. The fresh add was never seen by the remove.
    let base = set(&[(5, 1)]);
    let target = set(&[(5, 2)]);
    let source = set(&[]);
    let result = merged(&base, &target, &source);
    assert_eq!(result, set(&[(5, 2)]));
    assert!(members(&result).contains(&5));
}

#[test]
fn a_side_that_is_not_strictly_ascending_is_refused() {
    let canonical = set(&[(1, 1)]);
    let unsorted = set(&[(2, 1), (1, 1)]);
    let duplicated = set(&[(1, 1), (1, 1)]);
    assert_eq!(
        reconcile_additive_set(&canonical, &unsorted, &canonical),
        None
    );
    assert_eq!(
        reconcile_additive_set(&duplicated, &canonical, &canonical),
        None
    );
    assert_eq!(
        reconcile_additive_set(&canonical, &canonical, &duplicated),
        None
    );
}

fn small_set() -> impl Strategy<Value = Vec<SetEntry>> {
    prop::collection::btree_set((0u64..4, 0u64..3), 0..6).prop_map(|entries| {
        entries
            .into_iter()
            .map(|(member, tag)| SetEntry { member, tag })
            .collect()
    })
}

proptest! {
    #[test]
    fn the_merge_is_the_ascending_listing_of_both_kept_and_new_adds(
        base in small_set(), target in small_set(), source in small_set(),
    ) {
        let result = merged(&base, &target, &source);
        prop_assert!(result.windows(2).all(|pair| (pair[0].member, pair[0].tag) < (pair[1].member, pair[1].tag)));
        let expected: Vec<SetEntry> = {
            let all: BTreeSet<(u64, u64)> = target.iter().chain(&source)
                .map(|entry| (entry.member, entry.tag)).collect();
            all.into_iter().map(|(member, tag)| SetEntry { member, tag })
                .filter(|entry| {
                    let (b, t, s) = (base.contains(entry), target.contains(entry), source.contains(entry));
                    (t && s) || (t && !b) || (s && !b)
                })
                .collect()
        };
        prop_assert_eq!(result, expected);
    }

    #[test]
    fn exchanging_sides_keeps_the_same_listing(
        base in small_set(), a in small_set(), b in small_set(),
    ) {
        prop_assert_eq!(merged(&base, &a, &b), merged(&base, &b, &a));
    }

    #[test]
    fn three_branches_fold_to_one_listing_in_either_grouping(
        base in small_set(), a in small_set(), b in small_set(), c in small_set(),
    ) {
        let left = merged(&base, &merged(&base, &a, &b), &c);
        let right = merged(&base, &a, &merged(&base, &b, &c));
        prop_assert_eq!(left, right);
    }

    #[test]
    fn merging_a_set_with_itself_keeps_it(base in small_set(), a in small_set()) {
        prop_assert_eq!(merged(&base, &a, &a), a);
    }
}
