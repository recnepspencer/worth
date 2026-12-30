//! Admission of an existing declared entity name to an authored naming batch.
//! A table binding does not by itself declare typed split rules. Both ends
//! must stay in that table, outside the producer and typed split protocols.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn admit_entity_batch(table: u32, source: u32, destination: u32, typed_splits: bool, producer_owned: bool) -> (ok: bool);
    ensures {
        ok ==> source == table && destination == table,
        typed_splits || producer_owned ==> !ok,
        source == table && destination == table && !(typed_splits || producer_owned) ==> ok,
    }
    body {
        !typed_splits && !producer_owned && source == table && table == destination
    }
}

// A merge consumes a declared entity name even on a scheme with no split
// roles. Only a new typed side also needs a name with no previous life.
verus_fn! {
    pub(crate) fn admit_entity_rebirth(bound: bool, typed_splits: bool, new_side: bool, consumed: bool) -> (ok: bool);
    ensures {
        bound && consumed ==> !ok,
        typed_splits && new_side ==> !ok,
        (!bound || !consumed) && (!typed_splits || !new_side) ==> ok,
    }
    body {
        !(bound && consumed || typed_splits && new_side)
    }
}
