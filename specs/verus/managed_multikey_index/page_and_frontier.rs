//! proof-mirror: crates/worth-relational-indexes/src/multikey_postings/bm25_topk.rs:136-303 sha256:a27ddc508808bc76101c939ced3df21e5b71dad728e2dfb397de80a3a415b9fb
//! proof-mirror: crates/worth-relational-indexes/src/multikey_postings/posting_tree.rs:57-137 sha256:a5532312bbbaeec7df36038d19af57a589d26f1911051acda4c220237743af1a
//! proof-mirror: crates/worth-relational-indexes/src/multikey_postings/persisted_pages.rs:151-334 sha256:0a2f4324923aa0daa4df5666658df8555a2d8f8df075b7333ac3deddbd871b16
use vstd::prelude::*;

verus! {

const MAX_PAGE_BYTES: usize = 64 * 1024;

/// The bounded writer tests the remaining capacity before appending bytes.
fn fits_page(len: usize, append: usize) -> (fits: bool)
    requires len <= MAX_PAGE_BYTES
    ensures fits <==> len + append <= MAX_PAGE_BYTES
{
    append <= MAX_PAGE_BYTES - len
}

struct Stamp {
    incarnation: u64,
    lineage: u64,
    domain: u64,
    version: u32,
    basis: u64,
}

fn stamp_admitted(expected: &Stamp, captured: &Stamp, covered: u64, digest_matches: bool)
    -> (accepted: bool)
    requires captured.basis <= covered
    ensures accepted ==> captured.incarnation == expected.incarnation,
            accepted ==> captured.lineage == expected.lineage,
            accepted ==> captured.domain == expected.domain,
            accepted ==> captured.version == expected.version,
            accepted ==> captured.basis <= expected.basis,
            accepted ==> covered == expected.basis && digest_matches,
{
    captured.incarnation == expected.incarnation
        && captured.lineage == expected.lineage
        && captured.domain == expected.domain
        && captured.version == expected.version
        && captured.basis <= expected.basis
        && digest_matches
        && covered == expected.basis
}

spec fn saturating_score(a: nat, b: nat) -> nat {
    if a + b > u64::MAX as nat { u64::MAX as nat } else { a + b }
}

proof fn combined_bound_remains_sound(
    left: nat,
    right: nat,
    left_bound: nat,
    right_bound: nat,
    threshold: nat,
)
    requires left <= left_bound, right <= right_bound,
            saturating_score(left_bound, right_bound) < threshold
    ensures saturating_score(left, right) < threshold
{
}

proof fn underbounding_loses_a_winner()
    ensures saturating_score(215, 12) > 100 > saturating_score(0, 12)
{
}

spec fn new_nodes(steps: Seq<nat>) -> nat
    decreases steps.len()
{
    if steps.len() == 0 { 0 } else { steps.first() + new_nodes(steps.drop_first()) }
}

proof fn copied_path_nodes(steps: Seq<nat>)
    requires forall|i: int| 0 <= i < steps.len() ==> steps[i] <= 3
    ensures new_nodes(steps) <= 3 * steps.len()
    decreases steps.len()
{
    if steps.len() > 0 {
        assert forall|i: int| 0 <= i < steps.drop_first().len()
            implies steps.drop_first()[i] <= 3 by {
            assert(steps.drop_first()[i] == steps[i + 1]);
        }
        copied_path_nodes(steps.drop_first());
    }
}

}
