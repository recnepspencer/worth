//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:28-28 sha256:fc935f537341e7d70274eb29d6943fbbc614c4e46fdcb865259cc3849e97f7a2
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/frame.rs:24-27 sha256:53dbc179cd35aba2038306315a81edb2224071408406d0039544e151a151d7d6
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/frame.rs:192-211 sha256:d25f6b9391e9196e75946e20e60057342ee184b7e7dde8c08396166c3762579a
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks.rs:119-148 sha256:4dbaa88ccd8ce968b334765d69eec3b90b25477feee5b95a463e9b42f604e1f0
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/chunks/checkpoint.rs:14-54 sha256:cc225fdf0525f43cb79d00d8bacd75df5d8e72c9a423efa5d1ba8e3a2b7b0380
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

spec fn checkpoint_wal(receipts: Seq<u64>) -> (Seq<u64>, nat) {
    (receipts, 0)
}

proof fn retiring_redo_preserves_manifest_admission(
    prior: Seq<u64>, planned: Seq<u64>, receipts: Seq<u64>, manifest_durable: bool,
)
    ensures
        checkpoint_wal(receipts).1 == 0,
        select(prior, planned, checkpoint_wal(receipts).0, manifest_durable)
            == select(prior, planned, receipts, manifest_durable),
{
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

// A locator is admitted before its record is opened. These are the same
// bounds and final-locator test used by the protected Rust reader.
spec fn admits_locator(length: nat, remaining: nat, left: nat) -> bool {
    left > 0 && 0 < length && length <= u32::MAX as nat && length <= remaining
        && ((left == 1) == (length == remaining))
}

spec fn sum_lengths(lengths: Seq<nat>) -> nat
    decreases lengths.len()
{
    if lengths.len() == 0 { 0 } else { lengths[0] + sum_lengths(lengths.drop_first()) }
}

spec fn read_to_eof(lengths: Seq<nat>, remaining: nat, left: nat) -> bool
    decreases lengths.len()
{
    if lengths.len() == 0 {
        remaining == 0 && left == 0
    } else {
        admits_locator(lengths[0], remaining, left)
            && read_to_eof(
                lengths.drop_first(),
                (remaining - lengths[0]) as nat,
                (left - 1) as nat,
            )
    }
}

proof fn admitted_tail_spends_the_declared_payload(lengths: Seq<nat>, remaining: nat, left: nat)
    requires read_to_eof(lengths, remaining, left)
    ensures
        sum_lengths(lengths) == remaining,
        lengths.len() == left,
        forall |i: int| 0 <= i < lengths.len() ==> 0 < #[trigger] lengths[i] <= u32::MAX as nat,
    decreases lengths.len()
{
    reveal(read_to_eof);
    reveal(sum_lengths);
    if lengths.len() > 0 {
        let next = lengths.drop_first();
        let length = lengths[0];
        admitted_tail_spends_the_declared_payload(next, (remaining - length) as nat, (left - 1) as nat);
        assert forall |i: int| 0 <= i < lengths.len() implies
            0 < #[trigger] lengths[i] <= u32::MAX as nat by {
            if i > 0 {
                assert(lengths[i] == next[i - 1]);
            }
        };
    }
}

proof fn the_last_locator_exhausts_exactly(length: nat, remaining: nat, left: nat)
    requires admits_locator(length, remaining, left)
    ensures
        left == 1 ==> length == remaining,
        left > 1 ==> length < remaining,
{
}

// The chunked form counts 32-byte locators in the physical record, not
// logical payload bytes. The frame has a 96-byte prefix and 32-byte spine rows.
spec fn admits_record_size(spine: nat, count: nat, logical: nat, record: nat) -> bool {
    spine <= 64 && 0 < count && count <= u32::MAX as nat && count <= logical
        && record == 96 + spine * 32 + count * 32
        && record <= u64::MAX as nat
}

proof fn physical_manifest_holds_exactly_its_locators(
    spine: nat, count: nat, logical: nat, record: nat,
)
    requires admits_record_size(spine, count, logical, record)
    ensures
        record - (96 + spine * 32) == count * 32,
        (record - (96 + spine * 32)) / 32 == count,
        (record - (96 + spine * 32)) % 32 == 0,
{
    vstd::arithmetic::div_mod::lemma_fundamental_div_mod_converse(
        record - (96 + spine * 32), 32, count as int, 0,
    );
}

proof fn a_complete_selection_matches_both_header_and_payload(
    lengths: Seq<nat>, spine: nat, count: nat, logical: nat, record: nat,
)
    requires
        admits_record_size(spine, count, logical, record),
        read_to_eof(lengths, logical, count),
    ensures
        record == 96 + spine * 32 + lengths.len() * 32,
        sum_lengths(lengths) == logical,
        forall |i: int| 0 <= i < lengths.len() ==> 0 < #[trigger] lengths[i] <= u32::MAX as nat,
{
    admitted_tail_spends_the_declared_payload(lengths, logical, count);
}

}
