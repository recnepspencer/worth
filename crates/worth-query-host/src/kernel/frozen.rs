//! A class transition may touch its state alone at either frozen boundary.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn member_guard(old_frozen: bool, new_frozen: bool, changed: bool) -> (allowed: bool);
    ensures {
        allowed <==> !changed || !(old_frozen || new_frozen),
    }
    body {
        !changed || !(old_frozen || new_frozen)
    }
}
