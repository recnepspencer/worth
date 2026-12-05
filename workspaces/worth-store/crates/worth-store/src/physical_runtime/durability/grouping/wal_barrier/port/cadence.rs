//! Commit-policy cadence of the group barrier: which flush a group waits for,
//! groups acknowledged at their WAL write, and the full flushes that keep
//! unflushed WAL bytes a recoverable prefix.

use worth_store_physical_backend::SyncStrength;

use super::super::{
    acknowledgement::UnflushedWalTail, PhysicalWalGroupBarrierDeclaration,
    PhysicalWalGroupBarrierFailureCause, PhysicalWalGroupBarrierOutcome,
    PhysicalWalGroupBarrierSettlement, WalGroupAcknowledgement,
};
use super::{indeterminate, PhysicalWalGroupBarrierPort};
use crate::physical_runtime::{
    PhysicalEffectRecoveryObligation, PhysicalWorkSettlementEvidence,
    SealedPhysicalDurabilityGroupMembers, WalDurablePhysicalMutationMembers,
};

impl PhysicalWalGroupBarrierPort {
    pub(super) fn acknowledgement(
        &self,
        requirement: crate::physical_runtime::durability::WalCommitRequirement,
    ) -> WalGroupAcknowledgement {
        let ordinal = self.cadence.next_ordinal();
        if requirement == crate::physical_runtime::durability::WalCommitRequirement::FullSync {
            return WalGroupAcknowledgement::FULL;
        }
        let barrier_weaker = self.runtime.upgrade().is_some_and(|runtime| {
            runtime
                .executor
                .record_serving_media()
                .barrier_sync_is_weaker_than_full()
        });
        WalGroupAcknowledgement::select(
            self.durability.commit_durability(),
            barrier_weaker,
            ordinal,
        )
    }

    /// Acknowledges a group at its WAL write. The group's last append effect
    /// is its ordering point; a later full flush covers it.
    pub(super) fn settle_written(
        &self,
        appended: SealedPhysicalDurabilityGroupMembers,
        declaration: PhysicalWalGroupBarrierDeclaration,
    ) -> PhysicalWalGroupBarrierOutcome {
        let last_append = appended
            .members()
            .last()
            .expect("sealed groups are nonempty")
            .mutation()
            .settlement()
            .clone();
        let Some(settlement) =
            PhysicalWalGroupBarrierSettlement::bind_written(&declaration, &last_append)
        else {
            return indeterminate(appended, PhysicalEffectRecoveryObligation::Cleared);
        };
        // Charged before the bytes join the durable range, so a checkpoint
        // that reads the range also finds them in the tail it flushes.
        self.cadence
            .note_barrier(declaration.acknowledgement(), declaration.written_tail());
        if !self.wal.record_durable_barrier(
            declaration.scope().lsn_start(),
            declaration.scope().lsn_end_exclusive(),
        ) {
            return indeterminate(appended, PhysicalEffectRecoveryObligation::Cleared);
        }
        match WalDurablePhysicalMutationMembers::derive(appended, settlement) {
            Ok(durable) => PhysicalWalGroupBarrierOutcome::Durable(durable),
            Err(appended) => {
                self.wal.seal_for_inspection();
                indeterminate(appended, PhysicalEffectRecoveryObligation::Cleared)
            }
        }
    }

    /// Before a group in another segment is acknowledged, the unflushed tail
    /// of the completed previous segment is fully flushed.
    pub(super) fn flush_tail_before_segment(
        &self,
        segment: u64,
    ) -> Result<(), PhysicalWalGroupBarrierFailureCause> {
        match self.cadence.tail_before_segment(segment) {
            Some(tail) => self.flush_tail(tail),
            None => Ok(()),
        }
    }

    /// Fully flushes every WAL byte acknowledged without a flush. Checkpoint
    /// publication calls this first, so a checkpoint never covers WAL bytes
    /// that a power loss could still remove.
    pub(in crate::physical_runtime) fn flush_unflushed_tail(
        &self,
    ) -> Result<(), PhysicalWalGroupBarrierFailureCause> {
        match self.cadence.unflushed() {
            Some(tail) => self.flush_tail(tail),
            None => Ok(()),
        }
    }

    fn flush_tail(
        &self,
        tail: UnflushedWalTail,
    ) -> Result<(), PhysicalWalGroupBarrierFailureCause> {
        let scope = tail
            .scope()
            .ok_or(PhysicalWalGroupBarrierFailureCause::RuntimeReleased)?;
        let command = self.prepare_command(
            scope,
            tail.artifact.clone(),
            tail.binding_digest(),
            SyncStrength::Full,
        )?;
        let outcome = self
            .execution
            .execute_physical_work(command)
            .map_err(PhysicalWalGroupBarrierFailureCause::PreEffect)?;
        match outcome.into_settled().into_evidence() {
            PhysicalWorkSettlementEvidence::WalBarrier { .. } => {
                self.cadence
                    .note_full_flush(tail.segment, tail.lsn_end_exclusive);
                Ok(())
            }
            _ => {
                self.wal.seal_for_inspection();
                Err(PhysicalWalGroupBarrierFailureCause::RuntimeReleased)
            }
        }
    }
}
