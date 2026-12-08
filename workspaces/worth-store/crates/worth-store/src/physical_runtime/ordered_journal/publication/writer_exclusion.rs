//! Root-changing maintenance outside a managed mutation excludes commits.
//!
//! A managed mutation publishes the committed WAL-first chain only after it
//! holds the exclusive pending publication, so no commit executes beside it.
//! Home maintenance that publishes the chain or reclaims space directly, from
//! a thread that runs beside commits, instead holds the Home journal writer:
//! a commit then waits at writer admission, bounded by its own deadline,
//! rather than racing the publication or refusing beside a reclaim fence.
use super::admission::admit_home_writer;
use super::*;

impl ServingPhysicalRuntime {
    /// Runs `work` while no Home journal writer can publish. `None` when the
    /// writer was not free before `deadline`, or `interruption` stopped the
    /// wait first; `work` then never ran.
    pub fn excluding_home_journal_writers<R>(
        &self,
        deadline: PhysicalMutationDeadline,
        interruption: Option<&worth_execution::ExecutionInterruptionView>,
        work: impl FnOnce() -> R,
    ) -> Option<R> {
        let _operation = self.enter_serving_operation().ok()?;
        let writer = admit_home_writer(self, &[], deadline, interruption).ok()?;
        let result = work();
        drop(writer);
        Some(result)
    }

    /// Whether at least one Home journal writer is currently waiting for
    /// admission behind the active holder.
    pub fn has_waiting_home_journal_writer(&self) -> bool {
        self.ordered_journal_owner()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .writer_waiters
            > 0
    }
}
