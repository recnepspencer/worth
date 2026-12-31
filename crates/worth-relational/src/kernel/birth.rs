//! Branch numbers and transaction stamps reflect private history. Only
//! the name, principal and scope select a run within a table and owner.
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
    /// Coordinate equality for all inputs gives both non-interference
    /// under private stamp changes and separation on each coordinate.
    pub(crate) fn birth_partition(
        _branch: u64, _stamp: TransactionStamp,
        branch_key: [u8; 32], actor_key: Option<u128>, scope: u64,
    ) -> (partition: ([u8; 32], Option<u128>, u64));
    ensures {
        partition.0 == branch_key,
        partition.1 == actor_key,
        partition.2 == scope,
    }
    body {
        (branch_key, actor_key, scope)
    }
}

// K is a reference to the opaque nonzero BirthKey. Only the store can
// construct it. The MAC takes exactly the admitted tuple for both mints.
verus_fn! {
    pub(crate) fn birth_seed<K: Copy>(
        secret: Option<K>, partition: [u8; 32], run: u64,
    ) -> (input: Option<(K, [u8; 32], u64)>);
    ensures {
        input.is_some() <==> secret.is_some() && run > 0,
        input matches Some((key, digest, number)) ==> (
            secret == Some(key) && digest == partition && number == run
        ),
    }
    body {
        match secret {
            Some(key) if run > 0 => Some((key, partition, run)),
            Some(_) | None => None,
        }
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
