//! Equality of canonical bytes. A digest only finds candidates.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_loop_fn! {
    /// Whether two canonical encodings are the same bytes.
    pub fn same_bytes(left: &Vec<u8>, right: &Vec<u8>) -> (same: bool);
    ensures { same == (left@ == right@), }
    init {
        let mut index: usize = 0;
        if left.len() != right.len() {
            return false;
        }
    }
    while (index < left.len() && left.get(index) == right.get(index))
    invariant {
        left@.len() == right@.len(),
        index <= left@.len(),
        forall|i: int| 0 <= i < index ==> left@[i] == right@[i],
    }
    decreases { left.len() - index }
    step { index += 1; }
    after {
        let same = index == left.len();
        verified! { if same { assert(left@ =~= right@); } }
        same
    }
}

verus_fn! {
    /// Whether two field images are the same, absence included.
    pub fn same_image(left: &Option<Vec<u8>>, right: &Option<Vec<u8>>) -> (same: bool);
    ensures { same == image_eq(*left, *right), }
    body {
        match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => same_bytes(left, right),
            (None, Some(_)) | (Some(_), None) => false,
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Two field images hold the same bytes, or are both absent.
    pub open spec fn image_eq(left: Option<Vec<u8>>, right: Option<Vec<u8>>) -> bool {
        match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => left@ == right@,
            _ => false,
        }
    }
}
