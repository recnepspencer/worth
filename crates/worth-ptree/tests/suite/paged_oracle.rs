//! Any sequence of batches, flushes and reopens leaves a paged tree that
//! answers like a `BTreeMap` and keeps its full structural invariant, and
//! every earlier version still reads as it did.
use std::collections::BTreeMap;

use proptest::prelude::*;
use worth_ptree::Edit;

use crate::paged_store::PageStore;
use crate::tree_shape::assert_shape;
use crate::{reopened, stamp, PagedRows};

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn any_batches_across_flushes_and_reopens_match_the_oracle(
        batches in prop::collection::vec(
            (prop::collection::vec((0u64..600, prop::option::of(0u64..1_000)), 0..400), any::<bool>()),
            1..7,
        ),
    ) {
        let mut tree = PagedRows::new(PageStore::default());
        let mut oracle = BTreeMap::new();
        let mut versions = Vec::new();
        for (batch, flush) in batches {
            let edits: Vec<_> = batch
                .into_iter()
                .map(|(key, value)| match value {
                    Some(seq) => Edit::Put(key, stamp(seq)),
                    None => Edit::Remove(key),
                })
                .collect();
            for edit in &edits {
                match edit {
                    Edit::Put(key, value) => oracle.insert(*key, *value),
                    Edit::Remove(key) => oracle.remove(key),
                };
            }
            tree = tree.edit_batch(edits).expect("edit");
            if flush {
                tree = reopened(&tree);
                assert_shape(&tree);
            }
            prop_assert!(tree.iter().map(Result::unwrap).eq(oracle.iter().map(|(key, value)| (*key, *value))));
            let whole = tree.range_summary(&0..=&600).expect("summary");
            prop_assert_eq!((whole.count(), whole.max_stamp()), (oracle.len() as u64, oracle.values().max().copied()));
            versions.push((tree.clone(), oracle.clone()));
        }
        for (version, frozen) in versions {
            prop_assert!(version.iter().map(Result::unwrap).eq(frozen.into_iter()));
        }
    }
}
