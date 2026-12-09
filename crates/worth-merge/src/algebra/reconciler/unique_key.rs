//! Correspondence by a declared unique key.

use crate::algebra::canonical_bytes::same_bytes;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One record a digest bucket holds.
    #[derive(Debug, Clone, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct KeyedCandidate {
        pub digest: Vec<u8>,
        pub key: Vec<u8>,
    }
}

merge_loop_fn! {
    /// The candidate whose canonical key is `key`.
    ///
    /// A digest only skips candidates. Two keys that share one are still two
    /// keys, so the bytes decide.
    ///
    /// Complexity: O(candidates).
    pub fn corresponding_key(digest: &Vec<u8>, key: &Vec<u8>, bucket: &Vec<KeyedCandidate>)
        -> (found: Option<usize>);
    ensures {
        match found {
            Some(index) => index < bucket@.len()
                && bucket@[index as int].key@ == key@
                && bucket@[index as int].digest@ == digest@,
            None => forall|i: int| #![trigger bucket@[i]] 0 <= i < bucket@.len() ==>
                bucket@[i].key@ != key@ || bucket@[i].digest@ != digest@,
        },
    }
    init { let mut index: usize = 0; }
    while (index < bucket.len())
    invariant {
        index <= bucket@.len(),
        forall|i: int| #![trigger bucket@[i]] 0 <= i < index ==>
            bucket@[i].key@ != key@ || bucket@[i].digest@ != digest@,
    }
    decreases { bucket@.len() - index }
    step {
        let corresponds = match bucket.get(index) {
            Some(candidate) => same_bytes(&candidate.digest, digest) && same_bytes(&candidate.key, key),
            None => false,
        };
        if corresponds {
            return Some(index);
        }
        index += 1;
    }
    after { None }
}
