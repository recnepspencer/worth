//! proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:79-104 sha256:fc6b249baef474bb95bbb0283c6ee6cdb89bf8909271f64c5412e9b0303e717b
//! proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:203-259 sha256:3e23d68268cdb3a41887d4760fdad07e20ed122598bd1102b746b805c752f83e
//! proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage/fork_walk_step.rs:5-42 sha256:223937bfa10f6fe3c738d336a0d8c9d5771f97f542a5f2def15befb27ed6b3d7
//! proof-mirror: crates/worth-relational-indexes/src/indexes/authority/checkpoint_admission.rs:135-204 sha256:f87be35731f4246815f1e338a6cc6a8c903b34e137c3efa5d31665edcac1cb03
//! proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:22-73 sha256:a3f7cb70fd78e9f2281674c989c42e6cc10989ef5c319cffb3f626abeb9b049b
//! proof-mirror: crates/worth-relational-indexes/src/indexes/authority/checkpoint_admission.rs:261-289 sha256:99f38a59fdb903d2f2b9f0638e9cb3a1eff5b7174e811c4d2bbfe9c67b675502
//! proof-mirror: crates/worth-relational-indexes/src/indexes/authority/checkpoint_admission.rs:31-84 sha256:71787af0f1eff45841a0a7196c177a530621036d583c0117ed342b209b2b2a51
//! proof-mirror: crates/worth-relational-durability/src/durability/derived_index_artifacts/cold_checkpoint.rs:207-218 sha256:1592df34989deb5fafc041e66b5c51183ebeb760d44808ba711177b2f33e3f52
//! proof-mirror: crates/worth-relational-indexes/src/runtime/state/subsystems/indexing/checkpoint_image/captured_inputs.rs:45-59 sha256:f3f51357ba7a3e0e41e5f77161b6ac6f15fd8ebb7b1075bb3a32549ae3f3a2d5
//! proof-mirror: crates/worth-relational-durability/src/durability/derived_index_artifacts/original_capture.rs:40-49 sha256:b9f8076918f4298d968f8ca35ce3f66cdc624de4e04bb849aaa504b79b41664d
//! proof-mirror: crates/worth-relational-durability/src/durability/medium_recovery_readmission.rs:31-68 sha256:198ca3b1ed776edb8b62e5747b4aac30d1be9dcab174ee03e351b15711ea3bf3
//! proof-mirror: crates/worth-relational-durability/src/durability/medium_recovery_readmission.rs:92-107 sha256:11360ec77170ae5081cb2f5f99f3a76718edd581a56cdfa437a0e2fdf69d8475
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

proof fn unlinked_target_unreachable(
    edges: Seq<Option<Option<usize>>>, branch: usize, target: usize, fuel: nat,
)
    requires edge_at(edges, target).is_none(),
    ensures !on_lineage(edges, branch, target, fuel),
    decreases fuel,
{
    reveal(on_lineage);
    if fuel > 0 && branch != target {
        if let Some(Some(parent)) = edge_at(edges, branch) {
            unlinked_target_unreachable(edges, parent, target, (fuel - 1) as nat);
        }
    }
}

struct Binding {
    edges: Seq<Option<Option<usize>>>,
    first_parents: Seq<Option<usize>>,
    branch: usize,
    author: usize,
    scope: usize,
    source_commit: usize,
    fork: Option<(usize, usize)>,
    branch_scoped: bool,
    fuel: nat,
}

spec fn commit_allowed(b: Binding) -> bool {
    b.branch == b.author || match b.fork {
        Some((source, point)) => on_lineage(b.edges, source, b.author, b.fuel)
            && inherits(b.first_parents, point, b.source_commit),
        None => false,
    }
}

spec fn scope_allowed(b: Binding) -> bool {
    !b.branch_scoped || b.scope == b.branch || b.scope == b.author
        || on_lineage(b.edges, b.branch, b.scope, b.fuel)
}

spec fn binding_allowed(b: Binding) -> bool {
    commit_allowed(b) && scope_allowed(b)
}

enum AdmissionPath { Hot, Cold, Carry }

// Once the headers have been admitted, the eagerly verified content can only
// add a refusal. Cold and carry defer the region reads.
spec fn admits_binding(path: AdmissionPath, b: Binding, content_ok: bool) -> bool {
    if !binding_allowed(b) {
        false
    } else {
        match path {
            AdmissionPath::Hot => content_ok,
            AdmissionPath::Cold | AdmissionPath::Carry => true,
        }
    }
}

proof fn hot_cold_carry_parity(b: Binding, content_ok: bool)
    ensures
        admits_binding(AdmissionPath::Cold, b, content_ok) == binding_allowed(b),
        admits_binding(AdmissionPath::Carry, b, content_ok)
            == admits_binding(AdmissionPath::Cold, b, content_ok),
        admits_binding(AdmissionPath::Hot, b, content_ok)
            == (admits_binding(AdmissionPath::Cold, b, content_ok) && content_ok),
        admits_binding(AdmissionPath::Cold, b, content_ok) && b.branch != b.author ==>
            exists |source: usize, point: usize|
                #![trigger on_lineage(b.edges, source, b.author, b.fuel), inherits(b.first_parents, point, b.source_commit)]
                b.fork == Some((source, point))
                && on_lineage(b.edges, source, b.author, b.fuel)
                && inherits(b.first_parents, point, b.source_commit),
{
    if binding_allowed(b) && b.branch != b.author {
        if let Some((source, point)) = b.fork {
            assert(on_lineage(b.edges, source, b.author, b.fuel));
            assert(inherits(b.first_parents, point, b.source_commit));
        }
    }
}

proof fn foreign_scope_rejected(b: Binding, path: AdmissionPath, content_ok: bool)
    requires
        b.branch_scoped,
        b.scope != b.branch,
        b.scope != b.author,
        !on_lineage(b.edges, b.branch, b.scope, b.fuel),
    ensures !admits_binding(path, b, content_ok),
{
    assert(!scope_allowed(b));
}

proof fn sibling_or_child_scope_rejected(
    b: Binding, parent: usize, path: AdmissionPath, content_ok: bool,
)
    requires b.branch_scoped, b.scope != b.branch, b.scope != b.author, b.scope != parent,
        edge_at(b.edges, b.branch) == Some(Some(parent)),
        edge_at(b.edges, parent) == Some(None),
    ensures !admits_binding(path, b, content_ok),
{
    reveal_with_fuel(on_lineage, 3);
    assert(!on_lineage(b.edges, b.branch, b.scope, b.fuel));
    foreign_scope_rejected(b, path, content_ok);
}

proof fn forged_retired_scope_rejected(b: Binding, path: AdmissionPath, content_ok: bool)
    requires b.branch_scoped, b.scope != b.branch, b.scope != b.author,
        edge_at(b.edges, b.scope).is_none(),
    ensures !admits_binding(path, b, content_ok),
{
    unlinked_target_unreachable(b.edges, b.branch, b.scope, b.fuel);
    foreign_scope_rejected(b, path, content_ok);
}

proof fn inherited_commit_after_fork_rejected(
    b: Binding, source: usize, point: usize, path: AdmissionPath, content_ok: bool,
)
    requires b.branch != b.author, b.fork == Some((source, point)), point < b.source_commit,
    ensures !admits_binding(path, b, content_ok),
{
    reveal(inherits);
    assert(!commit_allowed(b));
}

proof fn retired_intermediate_binding_admitted(b: Binding, mid: usize, path: AdmissionPath)
    requires
        edge_at(b.edges, b.branch) == Some(Some(mid)),
        edge_at(b.edges, mid) == Some(Some(b.scope)),
        edge_at(b.edges, b.scope) == Some(Some(b.author)),
        edge_at(b.edges, b.author) == Some(None),
        b.branch != b.scope, mid != b.scope, mid != b.author, b.scope != b.author,
        b.fork == Some((mid, b.source_commit)), b.fuel == 4,
    ensures admits_binding(path, b, true),
{
    reveal_with_fuel(on_lineage, 5);
    reveal(inherits);
    assert(on_lineage(b.edges, mid, b.author, b.fuel));
    assert(on_lineage(b.edges, b.branch, b.scope, b.fuel));
    assert(binding_allowed(b));
}

struct ReadmissionKey {
    digest: nat,
    covered: nat,
    transitions: nat,
}

spec fn reuse_preflight(cached: ReadmissionKey, selected: Option<ReadmissionKey>) -> bool {
    match selected {
        Some(key) => key == cached,
        None => false,
    }
}

proof fn readmission_requires_selected_key(cached: ReadmissionKey, selected: Option<ReadmissionKey>)
    ensures
        reuse_preflight(cached, selected) == (selected == Some(cached)),
        !reuse_preflight(cached, None),
{
    if let Some(key) = selected {
        assert((key == cached) == (selected == Some(cached)));
    }
}

proof fn equal_cut_different_digest_misses(cached: ReadmissionKey, selected: ReadmissionKey)
    requires cached.covered == selected.covered, cached.transitions == selected.transitions,
        cached.digest != selected.digest,
    ensures !reuse_preflight(cached, Some(selected)),
{
    readmission_requires_selected_key(cached, Some(selected));
    assert(cached != selected);
}

}
