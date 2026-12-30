//! A durable review belongs to the reader and branch that received it.
//! Authentication covers the complete position. Its commit may be stale
//! because a receipt can still answer a retry.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn admit_review(authentic: bool, same_home: bool, same_reader: bool, same_branch: bool) -> (allowed: bool);
    ensures {
        allowed <==> authentic && same_home && same_reader && same_branch,
    }
    body {
        authentic && same_home && same_reader && same_branch
    }
}
