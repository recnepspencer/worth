use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    DurablePhysicalRootManifest, PersistedPhysicalRecoveryOperation,
    PhysicalRecordFormatDeclaration, ReleaseCustodyHeadEntryV1,
};

use super::{
    backing::LiveBackingWindow, heads::SelectedReleaseHeadStep, pending_batch::BatchEvidence,
    PendingReleaseEvent, ReleaseCertificateCapacityDenial as Denial,
};
use crate::physical_runtime::{
    durability::PhysicalCurrentRootOwner,
    recovery::{
        release_checkpoint::ReleaseCheckpoint,
        replay_wal::{DropRedo, RedoMember, RedoPayload},
    },
    recovery_residency::StoreRejoinResidentLedger,
};

impl PhysicalCurrentRootOwner {
    pub(in crate::physical_runtime) fn restore_release_checkpoint(
        &self,
        checkpoint: &ReleaseCheckpoint,
        entries: Vec<ReleaseCustodyHeadEntryV1>,
    ) -> Result<(), Denial> {
        let ceiling = self.recovery_allocation;
        let retained =
            super::backing::vector_heap_bytes(&entries).ok_or(Denial::CapacityExhausted)?;
        let mut resident = StoreRejoinResidentLedger::from_retained_with_limit(
            ceiling,
            retained,
            ceiling.byte_limit(),
        )
        .map_err(Denial::Resident)?;
        let mut restored = super::ReleaseLedgerState::from_verified_v2_source(
            checkpoint.accumulator,
            checkpoint.root.release_custody_head_root(),
            entries,
            &mut resident,
        )
        .map_err(|denial| match denial {
            super::reopen::RecoveredReleaseLedgerDenial::SelectedFactMismatch => {
                Denial::SelectedFactMismatch
            }
            super::reopen::RecoveredReleaseLedgerDenial::Resident(cause) => Denial::Resident(cause),
        })?;
        let ledger = restored
            .selected_mut()
            .ok_or(Denial::SelectedLedgerUnavailable)?;
        ledger.prepare_control_backing(&self.release_allocation, ceiling, 0)?;
        ledger.reserve_capture_custody(&self.release_allocation, ceiling, None)?;
        let mut state = self.lock_publication_state();
        use super::super::certificate_capacity::{
            CheckpointCustodyState, SealedTierEpochCustodyBasis,
        };
        let custody = match (state.current_root.tier_epoch_anchor(), checkpoint.tier) {
            (None, None) => CheckpointCustodyState::VerifiedLegacyNoCertificates,
            (Some(anchor), Some(tier)) if anchor == tier.anchor() => {
                CheckpointCustodyState::CertifiedTier(
                    SealedTierEpochCustodyBasis::new(
                        tier.intent(),
                        tier.intent_frame(),
                        tier.completed_frame(),
                    )
                    .ok_or(Denial::SelectedFactMismatch)?,
                )
            }
            _ => return Err(Denial::SelectedFactMismatch),
        };
        state.release_ledger = restored;
        state.checkpoint_custody = custody;
        Ok(())
    }

    /// Installs the same checkpoint batch and head transition as live release,
    /// using the exact verified WAL fate under the exclusive startup lease.
    pub(in crate::physical_runtime) fn restore_release_step(
        &self,
        member: &RedoMember,
        successor: &DurablePhysicalRootManifest,
        format: PhysicalRecordFormatDeclaration,
    ) -> Result<(), Denial> {
        let RedoPayload::Projection { projection, drop } = &member.payload else {
            return Ok(());
        };
        let operation = projection.operation();
        let Some(claim) = operation.release_head_tree_claim() else {
            return Ok(());
        };
        if member.binding.group().member_count().get() != 1
            || projection.source_root_generation().checked_add(1) != Some(successor.generation())
            || successor.release_custody_head_root() != claim.result_root()
        {
            return Err(Denial::SelectedFactMismatch);
        }
        let step = SelectedReleaseHeadStep::new(
            claim.source_root(),
            claim.result_root(),
            claim.mutation(),
        );
        let mut state = self.lock_publication_state();
        let ledger = state
            .release_ledger
            .selected_mut()
            .ok_or(Denial::SelectedLedgerUnavailable)?;
        let transition = step.prepare(&ledger.effective_heads)?;
        let already_live = ledger.retained_requirement(self.recovery_allocation, 0, 0)?;
        let mut window = LiveBackingWindow::new(
            &self.release_allocation,
            &mut ledger.allocation_custody,
            self.recovery_allocation,
            already_live,
        )?;
        window.grow_vec(&mut ledger.pending_events, 1)?;
        match (operation, drop.as_deref()) {
            (
                PersistedPhysicalRecoveryOperation::RecordsDropped {
                    binding,
                    head_effect: Some(effect),
                    ..
                },
                Some(DropRedo::Released(descriptor)),
            ) => {
                let next = effect.next();
                let base = descriptor.base();
                if successor.tree_identity() != effect.tree_identity()
                    || successor.next_release_custody_head_block() != effect.result_next_block()
                    || next.descriptor_record() != binding.record()
                    || next.descriptor_frame_sha256() != binding.record_payload_sha256()
                    || next.source_basis_digest() != base.source_basis_digest()
                    || next.manifest_record() != base.manifest_record()
                    || next.manifest_frame_sha256() != base.manifest_frame_sha256()
                    || next.predecessor() != base.predecessor()
                    || next.cumulative_dropped() != base.cumulative_dropped()
                    || next.terminal() != base.terminal()
                    || descriptor.custody().request().idempotency()
                        != member.binding.idempotency_identity().bytes()
                    || descriptor.custody().request().fingerprint()
                        != member.binding.fingerprint().bytes()
                {
                    return Err(Denial::SelectedFactMismatch);
                }
                ledger
                    .effective_heads
                    .reserve_for_key_live(next.key(), &mut window)?;
                let batch = ledger.prepare_pending_batch(
                    BatchEvidence {
                        descriptor: *descriptor,
                        descriptor_record: binding.record(),
                        descriptor_frame_sha256: binding.record_payload_sha256(),
                        reservation_record: next.reservation_record(),
                        reservation_frame_sha256: next.reservation_frame_sha256(),
                        fate: member.release_fate.ok_or(Denial::SelectedFactMismatch)?,
                        candidate_root_generation: successor.generation(),
                        candidate_root_sha256: Sha256::digest(successor.encode(format)).into(),
                    },
                    step,
                )?;
                transition.apply(&mut ledger.effective_heads);
                ledger.install_pending_batch(batch);
            }
            (PersistedPhysicalRecoveryOperation::TerminalReleaseHeadRetired(retirement), None) => {
                let worth_store_physical_format::ReleaseCustodyHeadMutationV1::RetireTerminal {
                    expected_prior,
                } = retirement.mutation()
                else {
                    return Err(Denial::SelectedFactMismatch);
                };
                if successor.tree_identity() != retirement.tree_identity()
                    || successor.next_release_custody_head_block() != retirement.result_next_block()
                    || ledger.checkpoint_heads.head(expected_prior.key()) != Some(expected_prior)
                {
                    return Err(Denial::SelectedFactMismatch);
                }
                let event = PendingReleaseEvent::for_retirement(step)?;
                transition.apply(&mut ledger.effective_heads);
                ledger.pending_events.push(event);
            }
            _ => return Err(Denial::SelectedFactMismatch),
        }
        ledger.reserve_capture_custody(&self.release_allocation, self.recovery_allocation, None)
    }

    pub(in crate::physical_runtime) fn verify_reopened_release_root(&self) -> Result<(), Denial> {
        let state = self.lock_publication_state();
        let head = state.current_root.release_custody_head_root();
        if state
            .release_ledger
            .selected()
            .and_then(|ledger| ledger.effective_heads.root())
            != head
        {
            return Err(Denial::SelectedFactMismatch);
        }
        Ok(())
    }

    pub(in crate::physical_runtime) fn reopened_release_commitment(
        &self,
    ) -> Result<Option<(u64, [u8; 32])>, Denial> {
        let state = self.lock_publication_state();
        state
            .release_ledger
            .selected()
            .filter(|ledger| ledger.effective_heads.root().is_some())
            .map(|ledger| ledger.effective_heads.commitment())
            .transpose()
    }
}
