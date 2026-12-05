//! proof-mirror: crates/worth-relational-mutation/src/mvcc/transaction/owned_cascade.rs:256-267 sha256:bcb888abcee9156d79fe7df594422176edcc7d0d4aadb2810f037efdd2475509
//! proof-mirror: crates/worth-relational-mutation/src/mvcc/transaction/owned_cascade.rs:81-105 sha256:a3fa5920b1924af930ae383e97a74669fa8bdbe4d1ce77d4a95cddb035f9f023
//! proof-mirror: crates/worth-relational-publication/src/publication/ownership/retirement_admission/owned_members.rs:52-130 sha256:8cd274f77140df5b9d95295c91c368c5643bde2864f1c6b202a2010cefb1fa64
//! proof-mirror: crates/worth-relational-mutation/src/mvcc/transaction/owned_cascade/contract_fold.rs:7-11 sha256:ace8e54b8fa9e4ac4d89a46da22cd7c668a05a88059439f0737185faceb363fa
//! proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/deltas.rs:120-177 sha256:93a3ce88a9b588b159cbfa0cbefcc481c8f20912d27ea9e58948d02a108c9b06
//! proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/invariant_read.rs:16-120 sha256:c40f8ccce4a4ae1730c6c18db4f0834efae339999e129b71ceb0e370e56b4c35
//! proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/preview_delta.rs:13-48 sha256:6a0d0a802bcd772fa3fddb333d7d97099d92416aec70cd2ca1950fa009e37a4b
//! proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/preview_delta.rs:110-148 sha256:dcac27cc762094abe8e590ce938da152c5e8da0b19555351fbb7c713c77f407f
//! proof-mirror: crates/worth-relational-branch/src/indexes/data/join_leg_state.rs:75-93 sha256:a711f1d7bda5ae8e627a45e88dada0508563ca9e8f55e36ea57d4274f8f089dc

use vstd::prelude::*;

#[path = "../../../crates/worth-relational-mutation/src/mvcc/transaction/owned_cascade/contract_fold.rs"]
mod contract_fold;

verus! {

spec fn every_admits(policies: Seq<bool>) -> bool
    decreases policies.len(),
{
    policies.len() == 0 || (policies[0] && every_admits(policies.drop_first()))
}

proof fn every_admits_iff_all_policies(policies: Seq<bool>)
    ensures every_admits(policies) <==> forall|i: int| 0 <= i < policies.len() ==> #[trigger] policies[i],
    decreases policies.len(),
{
    if policies.len() > 0 {
        let suffix = policies.drop_first();
        every_admits_iff_all_policies(suffix);
        if every_admits(policies) {
            assert forall|i: int| 0 <= i < policies.len() implies #[trigger] policies[i] by {
                if i > 0 {
                    assert(suffix[i - 1] == policies[i]);
                }
            }
        }
        if forall|i: int| 0 <= i < policies.len() ==> #[trigger] policies[i] {
            assert forall|i: int| 0 <= i < suffix.len() implies #[trigger] suffix[i] by {
                assert(suffix[i] == policies[i + 1]);
            }
        }
    }
}

proof fn cascade_deletion_respects_all_contracts(requested: bool, admits: Seq<bool>)
    ensures (requested && every_admits(admits)) <==>
        (requested && forall|i: int| 0 <= i < admits.len() ==> #[trigger] admits[i]),
{
    every_admits_iff_all_policies(admits);
}

spec fn anchor_admitted(ownership: Seq<bool>, members: Seq<bool>, i: int) -> bool {
    ownership[i] && members[i]
}

proof fn retirement_checks_every_anchor(ownership: Seq<bool>, members: Seq<bool>)
    requires ownership.len() == members.len(),
    ensures (every_admits(ownership) && every_admits(members)) <==>
        (forall|i: int| 0 <= i < ownership.len() ==> #[trigger] anchor_admitted(ownership, members, i)),
{
    every_admits_iff_all_policies(ownership);
    every_admits_iff_all_policies(members);
    if every_admits(ownership) && every_admits(members) {
        assert forall|i: int| 0 <= i < ownership.len() implies #[trigger] anchor_admitted(ownership, members, i) by {
            assert(ownership[i]);
            assert(members[i]);
        }
    }
    if forall|i: int| 0 <= i < ownership.len() ==> #[trigger] anchor_admitted(ownership, members, i) {
        assert forall|i: int| 0 <= i < ownership.len() implies #[trigger] ownership[i] by {
            assert(anchor_admitted(ownership, members, i));
        }
        assert forall|i: int| 0 <= i < members.len() implies #[trigger] members[i] by {
            assert(anchor_admitted(ownership, members, i));
        }
    }
}

spec fn apply(current: int, delta: Seq<(int, int)>) -> (int, nat)
    decreases delta.len()
{
    if delta.len() == 0 {
        (current, 0)
    } else {
        let step = delta[0];
        let rest = apply(current - step.0 + step.1, delta.drop_first());
        (rest.0, rest.1 + 1)
    }
}

spec fn total(delta: Seq<(int, int)>, after: bool) -> int
    decreases delta.len()
{
    if delta.len() == 0 {
        0
    } else {
        let head = delta[0];
        (if after { head.1 } else { head.0 }) + total(delta.drop_first(), after)
    }
}

proof fn delta_matches_full_scan(untouched: int, delta: Seq<(int, int)>)
    ensures apply(untouched + total(delta, false), delta) ==
        (untouched + total(delta, true), delta.len()),
    decreases delta.len()
{
    if delta.len() > 0 {
        let step = delta[0];
        delta_matches_full_scan(untouched + step.1, delta.drop_first());
    }
}

spec fn removed_count(edges: Seq<bool>) -> nat
    decreases edges.len()
{
    if edges.len() == 0 {
        0
    } else {
        (if edges[0] { 1nat } else { 0nat }) + removed_count(edges.drop_first())
    }
}

spec fn inspected(edges: Seq<bool>, survivors_needed: nat) -> nat
    decreases edges.len()
{
    if survivors_needed == 0 || edges.len() == 0 {
        0
    } else {
        1 + inspected(
            edges.drop_first(),
            if edges[0] { survivors_needed } else { (survivors_needed - 1) as nat },
        )
    }
}

proof fn source_search_is_bounded_by_touched_removals_and_survivors(
    edges: Seq<bool>, survivors_needed: nat,
)
    ensures inspected(edges, survivors_needed) <= removed_count(edges) + survivors_needed,
    decreases edges.len()
{
    if survivors_needed > 0 && edges.len() > 0 {
        let next = if edges[0] { survivors_needed } else { (survivors_needed - 1) as nat };
        source_search_is_bounded_by_touched_removals_and_survivors(edges.drop_first(), next);
    }
}

} // verus!

fn main() {}
