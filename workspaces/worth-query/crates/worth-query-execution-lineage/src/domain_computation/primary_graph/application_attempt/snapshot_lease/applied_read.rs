//! Re-observe the fact through the same Native pin that served the operation.
use super::super::{
    WorthQueryApplicationFactKey as Key, WorthQueryApplicationObservedFact as Fact,
};
use super::WorthQueryApplicationSnapshotLease;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Denial;

impl WorthQueryApplicationSnapshotLease {
    /// Observe `key` at the applied image, when the lease has one, through a
    /// successor's own-output view.
    pub fn observe_applied(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        key: &Key,
    ) -> Option<Result<Fact, Denial>> {
        use super::super::read_set::fact_observation::observe_applied_fact;
        // A candidate holds no group state of its own: a group fact is
        // observed at the lease's commit basis, which the decision reader
        // admitted only where the candidate claimed no partition of its
        // scheme and left every member it rests on live (#361).
        if matches!(key, Key::PersistentGroup(_) | Key::PersistentNameHistory(_)) {
            return None;
        }
        Some(observe_applied_fact(
            execution,
            &self.layout,
            key,
            self.applied_projection()?,
        ))
    }
}
