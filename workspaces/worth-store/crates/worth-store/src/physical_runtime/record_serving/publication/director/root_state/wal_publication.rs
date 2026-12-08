//! Prepares groups for WAL and records their durable terminal outcomes.

use std::sync::Arc;
use worth_proof::NonEmpty;

use super::super::RecordPublicationDirector;
use crate::physical_runtime::{PreparedPhysicalMutation, RecordAppendDenial};

impl RecordPublicationDirector {
    pub(in super::super) fn plan_prepared_group_for_wal(
        &self,
        members: NonEmpty<PreparedPhysicalMutation>,
    ) -> Result<
        NonEmpty<PreparedPhysicalMutation>,
        (NonEmpty<PreparedPhysicalMutation>, RecordAppendDenial),
    > {
        let mut source = members.into_vec().into_iter();
        let mut planned = Vec::new();
        while let Some(member) = source.next() {
            match self.plan_prepared_data_for_wal(member) {
                Ok(member) => planned.push(member),
                Err((member, denial)) => {
                    planned.push(member);
                    planned.extend(source);
                    return Err((require_nonempty(planned), denial));
                }
            }
        }
        Ok(require_nonempty(planned))
    }
    pub(in crate::physical_runtime) fn persist_mutation_terminal(
        &self,
        terminal: &crate::physical_runtime::PhysicalMutationTerminalFact,
    ) -> Result<(), crate::physical_runtime::durability::PhysicalMutationTerminalizationDenial>
    {
        match terminal {
            crate::physical_runtime::PhysicalMutationTerminalFact::Completed(fact) => {
                self.roots.idempotency.record_completed(Arc::clone(fact))
            }
            crate::physical_runtime::PhysicalMutationTerminalFact::ProvenNoEffect(_) => Ok(()),
            crate::physical_runtime::PhysicalMutationTerminalFact::Indeterminate(fate) => {
                self.roots.idempotency.record_indeterminate(fate.clone())
            }
        }
    }
    /// Whether the next WAL-first commit publishes the backlog before its
    /// own WAL append, on its own worker. Inline, that is the soft bound;
    /// while a background drainer holds the delegation, only the hard bound,
    /// so a commit waits only when writers outrun the drain.
    pub(in super::super) fn committed_backlog_due(&self) -> bool {
        let bound = if self.roots.root_owner.backlog_drain_delegated() {
            BacklogBound::Hard
        } else {
            BacklogBound::Soft
        };
        self.committed_backlog_reaches(bound)
    }

    /// Whether the backlog has reached the soft bound at which a background
    /// drainer publishes it.
    pub(in crate::physical_runtime) fn committed_backlog_drain_due(&self) -> bool {
        self.committed_backlog_reaches(BacklogBound::Soft)
    }

    /// Committed resident bytes against the checkpoint memory limit, and the
    /// pool's dirty-frame headroom against its ceiling. Bytes a publication
    /// in flight has taken still count: they stay resident until it ends.
    fn committed_backlog_reaches(&self, bound: BacklogBound) -> bool {
        let memory = self
            .roots
            .durability
            .checkpoint_policy()
            .memory_limit()
            .get()
            .get();
        let (headroom, limit) = self.roots.residency.dirty_frame_headroom();
        let (memory_share, headroom_share) = match bound {
            BacklogBound::Soft => (memory / 2, limit / 2),
            BacklogBound::Hard => (memory, limit / 4),
        };
        let (has_backlog, backlog_bytes) = self.roots.root_owner.committed_backlog_state();
        has_backlog && (backlog_bytes >= memory_share || headroom < headroom_share)
    }
}

fn require_nonempty(members: Vec<PreparedPhysicalMutation>) -> NonEmpty<PreparedPhysicalMutation> {
    NonEmpty::try_from_vec(members)
        .unwrap_or_else(|_| unreachable!("group planning preserves nonempty membership"))
}

/// Soft: half the checkpoint memory limit of committed resident bytes, or
/// under half the dirty-frame ceiling left. Hard: the whole memory limit, or
/// under a quarter of the ceiling left.
#[derive(Clone, Copy)]
enum BacklogBound {
    Soft,
    Hard,
}
