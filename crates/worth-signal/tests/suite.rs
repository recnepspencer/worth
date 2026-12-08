//! The reactive kernel through its public API.
mod suite {
    mod async_lifecycle;
    mod delivery_window;
    mod dirty_cone;
    mod early_cutoff;
    mod explain_causes;
    mod lean_vectors;
    mod memo_tiers;
    mod parallel_waves;
    mod quint_traces;
    mod range_scan;
    mod temporal_gates;
    mod tolerance;
}

use std::num::NonZeroUsize;

use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_signal::{Batch, Graph, NodeId};

pub fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

/// Unbounded, uncancelled work under `policy`.
pub fn work(policy: ExecutionRequestPolicy) -> Work {
    Work::new(
        policy,
        ExecutionBudget::new(None, None),
        CancellationSource::new().token(),
    )
}

pub fn serial() -> Work {
    work(ExecutionRequestPolicy::Serial)
}

/// The policies every scheduling-independence test runs under.
pub fn policies() -> [ExecutionRequestPolicy; 4] {
    let automatic =
        |workers| ExecutionRequestPolicy::Automatic(NonZeroUsize::new(workers).expect("nonzero"));
    [
        ExecutionRequestPolicy::Serial,
        automatic(2),
        automatic(4),
        automatic(8),
    ]
}

/// Sets each input to its value in one commit numbered `seq`.
pub fn set_inputs<K, V>(graph: &mut Graph<K, V>, seq: u64, writes: &[(NodeId, V)])
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
{
    let mut batch = Batch::new();
    for (input, value) in writes {
        batch.set(*input, value.clone());
    }
    graph.commit(stamp(seq), batch).expect("commit");
}

/// A small deterministic generator, so sized tests need no seed plumbing.
pub struct Seed(pub u64);

impl Seed {
    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}
