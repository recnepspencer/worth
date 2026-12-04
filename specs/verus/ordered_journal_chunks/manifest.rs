//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:117-142 sha256:e1d610219432d2b0101d75d5bde45fcab06719755539e2ba98ded30bbd7f4ebc
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush.rs:207-220 sha256:10a84c9f368c61eb096b0a1709e8eb7a7471efae6c156b8a3f1b6432f3dacdec
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/read.rs:29-82 sha256:42a4c593b69ed13df898d8fbf78bebcde8b7ccbf49fdaf216d432242a73807b3
//! A manifest can name only the exact receipts produced by successful
//! physical chunk appends. Recovery selects the previous entry until the
//! manifest itself crosses the journal root decision.

use vstd::prelude::*;

verus! {

spec fn stage(planned: Seq<u64>, receipts: Seq<u64>, receipt: u64) -> Seq<u64>
    recommends receipts.len() < planned.len()
{
    if receipt == planned[receipts.len() as int] {
        receipts.push(receipt)
    } else {
        receipts
    }
}

spec fn select(
    prior: Seq<u64>,
    planned: Seq<u64>,
    receipts: Seq<u64>,
    manifest_durable: bool,
) -> Seq<u64> {
    if manifest_durable && receipts.len() == planned.len() {
        receipts
    } else {
        prior
    }
}

proof fn ordered_receipts_are_a_prefix(planned: Seq<u64>, receipts: Seq<u64>, receipt: u64)
    requires
        receipts.len() < planned.len(),
        receipts =~= planned.take(receipts.len() as int),
    ensures
        stage(planned, receipts, receipt)
            =~= planned.take(stage(planned, receipts, receipt).len() as int),
{
    let next = stage(planned, receipts, receipt);
    if receipt == planned[receipts.len() as int] {
        assert forall |index: int| 0 <= index < next.len() implies
            next[index] == planned[index] by {
            if index < receipts.len() {
                assert(receipts[index] == planned[index]);
            }
        };
    }
}

proof fn reopen_is_atomic(
    prior: Seq<u64>,
    planned: Seq<u64>,
    receipts: Seq<u64>,
    manifest_durable: bool,
)
    requires
        receipts.len() <= planned.len(),
        receipts =~= planned.take(receipts.len() as int),
    ensures
        !manifest_durable || receipts.len() < planned.len() ==>
            select(prior, planned, receipts, manifest_durable) == prior,
        manifest_durable && receipts.len() == planned.len() ==>
            select(prior, planned, receipts, manifest_durable) =~= planned,
{
    if receipts.len() == planned.len() {
        assert(receipts =~= planned);
    }
}

}
