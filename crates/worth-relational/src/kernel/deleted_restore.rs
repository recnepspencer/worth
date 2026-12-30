//! A kept row can restore an independent edge only to a standing endpoint.
//! Its name can return only over the exact retirement of the keeper's record.
//! Home supplies placement facts. Git compares decoded fields after localizing
//! the keeper, ignoring only the retirement clock and last placement scopes.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    /// A home record has no branch placement. An emitted endpoint waits for seal.
    pub fn stands_with(record_reference: bool, emitted: bool, placed: bool) -> (ok: bool);
    ensures {
        !record_reference && !emitted ==> (ok <==> placed),
        record_reference || emitted ==> ok,
    }
    body {
        record_reference || emitted || placed
    }
}

verus_items! {
    pub(crate) struct Restoration {
        pub(crate) key: [u8; 32],
        pub(crate) keeper: [u8; 32],
        pub(crate) current: [u8; 32],
        pub(crate) same_holder: bool,
        pub(crate) owner: Option<[u8; 16]>,
        pub(crate) last_owner: Option<[u8; 16]>,
        pub(crate) parents: Vec<[u8; 32]>,
        pub(crate) prior_parents: Vec<[u8; 32]>,
        pub(crate) same_history: bool,
        pub(crate) retired: bool,
        pub(crate) decided: bool,
        pub(crate) occupied: bool,
    }
}

verus_loop_fn! {
    pub(crate) fn restore_deleted_name(r: Restoration) -> (ok: bool);
    ensures {
        ok ==> r.keeper == r.key && r.current == r.key && r.same_holder,
        ok ==> r.owner == r.last_owner && r.parents@ == r.prior_parents@,
        ok ==> r.retired && r.same_history && !r.decided && !r.occupied,
        r.retired && r.same_history && r.keeper == r.key && r.current == r.key
            && r.same_holder && r.owner == r.last_owner && r.parents@ == r.prior_parents@
            && !(r.decided || r.occupied) ==> ok,
    }
    init {
        if r.keeper != r.key || r.current != r.key || !r.same_holder
            || r.owner != r.last_owner || !r.same_history || !r.retired
            || r.decided || r.occupied || r.parents.len() != r.prior_parents.len()
        {
            return false;
        }
        let mut i: usize = 0;
    }
    while (i < r.parents.len())
    invariant {
        i <= r.parents@.len() == r.prior_parents@.len(),
        forall|j: int| 0 <= j < i ==> #[trigger] r.parents@[j] == r.prior_parents@[j],
    }
    decreases { r.parents@.len() - i }
    step {
        match (r.parents.get(i), r.prior_parents.get(i)) {
            (Some(a), Some(b)) if *a == *b => {},
            _ => return false,
        }
        i += 1;
    }
    after {
        verified! { assert(r.parents@ =~= r.prior_parents@); }
        true
    }
}
