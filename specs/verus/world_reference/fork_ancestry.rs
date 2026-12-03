//! proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:69-94 sha256:fc6b249baef474bb95bbb0283c6ee6cdb89bf8909271f64c5412e9b0303e717b
//!
//! Checkpoint fork ancestry with a receipt lookup abstracted as a first-parent
//! table. The runtime charges one unit per lookup and preserves read failures.
use vstd::prelude::*;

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

}
