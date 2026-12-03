//! proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:74-99 sha256:fc6b249baef474bb95bbb0283c6ee6cdb89bf8909271f64c5412e9b0303e717b
//! proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:164-203 sha256:cb0dd31d2ca7c1bae220c8bec1d93d79d3bab9d0089072712c9437dd50ebc5f6
//! proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage/fork_walk_step.rs:5-42 sha256:223937bfa10f6fe3c738d336a0d8c9d5771f97f542a5f2def15befb27ed6b3d7
//! proof-mirror: crates/worth-relational-indexes/src/indexes/authority/checkpoint_admission.rs:135-204 sha256:f87be35731f4246815f1e338a6cc6a8c903b34e137c3efa5d31665edcac1cb03
//!
//! Checkpoint fork ancestry with a receipt lookup abstracted as a first-parent
//! table. The runtime charges one unit per lookup and preserves read failures.
use vstd::prelude::*;

#[path = "../../../crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage/fork_walk_step.rs"]
mod fork_walk_step;
use fork_walk_step::{step, ForkWalkStep};

verus! {

spec fn inherits(parents: Seq<Option<usize>>, current: usize, target: usize) -> bool
    decreases current,
{
    if current <= target {
        current == target
    } else if current < parents.len() {
        match parents[current as int] {
            Some(parent) if parent < current => inherits(parents, parent, target),
            _ => false,
        }
    } else {
        false
    }
}

fn inherits_fork_commit(parents: &Vec<Option<usize>>, fork: usize, target: usize)
    -> (result: (bool, usize))
    ensures
        result.0 == inherits(parents@, fork, target),
        result.1 <= (if target < fork { fork - target } else { 0 }),
{
    let mut current = fork;
    let mut visits: usize = 0;
    while current > target
        invariant
            current <= fork,
            inherits(parents@, current, target) == inherits(parents@, fork, target),
            visits <= (if target < fork { fork - target } else { 0 }),
            target < current ==> visits as int + current as int <= fork,
        decreases current,
    {
        visits += 1;
        reveal(inherits);
        if current >= parents.len() {
            return (false, visits);
        }
        let Some(parent) = parents[current] else {
            return (false, visits);
        };
        if parent >= current {
            return (false, visits);
        }
        current = parent;
    }
    reveal(inherits);
    (current == target, visits)
}


// A roster lookup distinguishes a missing name from an authenticated root.
spec fn edge_at(edges: Seq<Option<Option<usize>>>, branch: usize) -> Option<Option<usize>> {
    if branch < edges.len() { edges[branch as int] } else { None }
}

spec fn on_lineage(edges: Seq<Option<Option<usize>>>, branch: usize, target: usize, fuel: nat) -> bool
    decreases fuel,
{
    if fuel == 0 {
        false
    } else {
        match edge_at(edges, branch) {
            None => false,
            Some(_) if branch == target => true,
            Some(Some(parent)) => on_lineage(edges, parent, target, (fuel - 1) as nat),
            Some(None) => false,
        }
    }
}

fn recovered_lineage_contains(
    edges: &Vec<Option<Option<usize>>>, branch: usize, target: usize, fuel: usize,
) -> (answer: (bool, usize))
    ensures
        answer.0 == on_lineage(edges@, branch, target, fuel as nat),
        answer.1 <= fuel,
{
    let mut current = branch;
    let mut remaining = fuel;
    while remaining > 0
        invariant
            remaining <= fuel,
            on_lineage(edges@, current, target, remaining as nat)
                == on_lineage(edges@, branch, target, fuel as nat),
        decreases remaining,
    {
        let edge = if current < edges.len() { edges[current] } else { None };
        reveal(on_lineage);
        remaining -= 1;
        match step(edge, current == target) {
            ForkWalkStep::Stop(found) => return (found, fuel - remaining),
            ForkWalkStep::Parent(parent) => current = parent,
        }
    }
    reveal(on_lineage);
    (false, fuel)
}

proof fn missing_name_cannot_authorize(
    edges: Seq<Option<Option<usize>>>, branch: usize, target: usize, fuel: nat,
)
    requires edge_at(edges, branch).is_none(),
    ensures !on_lineage(edges, branch, target, fuel),
{
    reveal(on_lineage);
}

proof fn follows_two_retired_edges(
    edges: Seq<Option<Option<usize>>>, leaf: usize, mid: usize, grandmid: usize, root: usize,
)
    requires
        leaf != root, mid != root, grandmid != root,
        edge_at(edges, leaf) == Some(Some(mid)),
        edge_at(edges, mid) == Some(Some(grandmid)),
        edge_at(edges, grandmid) == Some(Some(root)),
        edge_at(edges, root) == Some(None),
    ensures on_lineage(edges, leaf, root, 4),
{
    reveal_with_fuel(on_lineage, 5);
}

// The binding decision consumes the same root, scope and commit facts in all
// three modes. Eager projection is an additional content check after the join.
spec fn binding_allowed(root: bool, affinity: bool, commit: bool, scope: bool) -> bool {
    root && affinity && commit && scope
}

enum AdmissionPath { Hot, Cold, Carry }

spec fn admits_binding(
    path: AdmissionPath, root: bool, affinity: bool, commit: bool, scope: bool,
) -> bool {
    match path {
        AdmissionPath::Hot | AdmissionPath::Cold | AdmissionPath::Carry =>
            binding_allowed(root, affinity, commit, scope),
    }
}

proof fn hot_cold_carry_parity(root: bool, affinity: bool, commit: bool, scope: bool)
    ensures
        admits_binding(AdmissionPath::Hot, root, affinity, commit, scope)
            == admits_binding(AdmissionPath::Cold, root, affinity, commit, scope),
        admits_binding(AdmissionPath::Cold, root, affinity, commit, scope)
            == admits_binding(AdmissionPath::Carry, root, affinity, commit, scope),
        (!commit || !scope) ==> forall |path: AdmissionPath|
            !#[trigger] admits_binding(path, root, affinity, commit, scope),
{
}

}
