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
