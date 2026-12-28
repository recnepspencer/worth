//! The counters a commit's derived settlement reports.

/// What settling one commit's derived outputs did. Rows settled across owners
/// and their own outputs are left out: only an operator's statistics count them.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DerivedReport {
    /// Distinct checkpoint targets brought into the settlement graph.
    pub loaded_targets: u64,
    /// Reader roots submitted to hydration across stages. Suppressed for witnessed rows.
    pub seed_visits: u64,
    /// Producer evaluations.
    pub evaluated: u64,
    /// Evaluations whose output came out equal, stopping propagation.
    pub cut_off: u64,
    /// Nodes found current by checking their reads, without evaluating.
    pub verified: u64,
    /// Range reads checked by their O(log N) summary.
    pub range_checks: u64,
    /// Settlement passes. Scalar chains settle together, while a new
    /// generation of subjects starts a further pass in the same commit.
    pub phases: u64,
    /// Ranked buckets tried on private snapshots, including rejected work.
    pub speculated_attempted: usize,
    /// Private buckets reused at the canonical frontier.
    pub speculated_accepted: usize,
    /// Attempts discarded, including invalidated suffixes.
    pub speculated_rejected: usize,
    /// Reused buckets that waited through a frontier change.
    pub retained_across_rescan: usize,
    /// Evaluation batches, including serial fallback and projection passes.
    pub settlement_waves: usize,
    /// Kahn frontiers that executed ranked work, including partial frontiers.
    pub dag_waves: usize,
    /// Dirty ranked roots executed, counted once per frontier across layers.
    pub dag_nodes_executed: usize,
    /// Authored and prerequisite footprint projections evaluated for this commit.
    pub footprint_updates: usize,
    /// Full-branch directory scans executed to reconstruct a missing footprint index.
    pub footprint_directory_scans: u64,
    /// Ordered rank lookups performed while maintaining the scheduler frontier.
    pub rank_lookups: u64,
    /// Nodes and producer queues the scheduler looked at, over every
    /// canonical and speculative decision of this commit. Always zero for a
    /// schema that settles rows across owners, where it would count them.
    pub scheduler_visits: u64,
    /// Largest number of rank chains dispatched together (one for serial work).
    pub max_in_flight: usize,
}
