//! Branch numbers and transaction stamps reflect private history. Every
//! branch in the Home draws from the same disclosure partition.
//! The caller supplies the two high waters for the same partition. Hashing
//! the resulting coordinates and storing the row are outside this kernel.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy)]
    pub(crate) struct TransactionStamp {
        pub head: [u8; 32],
        pub clock: u64,
        pub nonce: u64,
    }
}

verus_fn! {
    /// The reserved slot in the Home key must be zero for every branch.
    /// The slot seed uses exactly the same key as the durable counter.
    pub(crate) fn birth_partition(
        _branch: u64, _stamp: TransactionStamp, scope: u64,
    ) -> (partition: (u64, u64));
    ensures {
        partition.0 == 0 && partition.1 == scope,
    }
    body {
        (0, scope)
    }
}

verus_fn! {
    pub(crate) fn birth_run(durable: u64, issued: u64) -> (result: Option<u64>);
    ensures {
        result.is_some() <==> durable < u64::MAX && issued < u64::MAX,
        result matches Some(run) ==> (
            run > durable && run > issued
            && (run == durable + 1 || run == issued + 1)
        ),
    }
    body {
        let last = if issued > durable { issued } else { durable };
        if last == u64::MAX {
            None
        } else {
            Some(last + 1)
        }
    }
}

// Two disjoint drafts may land in reverse issue order. A late publication
// must never rewind the partition, including when the WAL is replayed.
verus_fn! {
    pub(crate) fn advance_birth(prior: u64, published: u64) -> (advance: bool);
    ensures {
        advance <==> prior < published,
    }
    body {
        published > prior
    }
}
