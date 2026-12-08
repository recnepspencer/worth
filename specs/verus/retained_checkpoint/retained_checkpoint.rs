// proof-mirror: crates/worth-relational-lineage/src/runtime/state/subsystems/lineage/naming_capture.rs:255-262 sha256:c6893ae35429f2ddc2c416bb2c5714e85eec96871d632aa529d8ae826dc03d1f
// proof-mirror: crates/worth-relational-branch/src/history/retention/owner/retired_roots.rs:101-134 sha256:3b3cf80654e2ea357b3d97c9e4f45a51effcd4378b5d940642fa10e8f109a02a
// proof-mirror: crates/worth-relational-lineage/src/runtime/state/subsystems/lineage/pinned_naming_basis.rs:25-57 sha256:ab59cd2c8e03bf57eb45f3cc5d168403ac2e51b893e27925ffea4d4d858cbe40
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger/checkpoint/review.rs:111-113 sha256:71bd9ba0c9f7e917374ba024e54803e2a0b3850358a4cd458ebf8fba2ba964f3
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/catalog/checkpoint.rs:54-67 sha256:d19a39943e9258761f902e08473c74f147c1666862e4151cb8728e004858bbef
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table_capture.rs:86-104 sha256:747bec2ea629f9d8c62b06ba0097804fb50acd4f1e5c3ec8b2ba492b2a80b9c5
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/historical_fork.rs:81-87 sha256:dda2e30cf358e47e3e8351e1a077a083f9710a277d7fc14649df6a0c96001582
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:85-91 sha256:3b4fff1df1b7e236b28bf3f6731e8db00851fa94f85e505a99b300e1a87d0d7d
use vstd::prelude::*;

verus! {

fn retain_review(cancelled: bool, imported: bool, retired: bool) -> (keep: bool)
    ensures
        !cancelled ==> keep,
        imported ==> keep,
        !retired ==> keep,
        cancelled && !imported && retired ==> !keep,
{
    !cancelled || imported || !retired
}

proof fn partition_choice_selects_exactly_a_visible_replacement(
    commits: Seq<int>, lower: int, written: int, replaced: int,
)
    requires
        0 <= lower <= commits.len(),
        forall|i: int| 0 <= i < lower ==> #[trigger] commits[i] < written,
        forall|i: int| lower <= i < commits.len() ==> #[trigger] commits[i] >= written,
        forall|i: int, j: int| 0 <= i <= j < commits.len() ==>
            #[trigger] commits[i] <= #[trigger] commits[j],
    ensures
        (lower < commits.len() && commits[lower] < replaced) <==>
            exists|i: int| 0 <= i < commits.len() && written <= #[trigger] commits[i] < replaced,
{
    if lower < commits.len() && commits[lower] < replaced {
        assert(written <= commits[lower] < replaced);
    }
    if exists|i: int| 0 <= i < commits.len() && written <= #[trigger] commits[i] < replaced {
        let i = choose|i: int| 0 <= i < commits.len() && written <= #[trigger] commits[i] < replaced;
        assert(i >= lower);
        assert(commits[lower] <= commits[i]);
    }
}

proof fn compacted_audit_prefix_and_tail_are_disjoint(cut: u64, position: u64)
    requires cut < u64::MAX,
    ensures position < cut + 1 <==> position <= cut,
{
}

}

fn main() {}
