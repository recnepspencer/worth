//! Foreground work that neither takes nor waits on a dispatch-selection turn.
//!
//! A commit's WAL frame append runs after its group sealed, its WAL
//! durability barrier after that append took effect, and root publication
//! (including multi-page frame writeback) holding the committed-publication
//! serial or after WAL durability, which a checkpoint's pre-drain needs. None
//! can be refused for an owed background turn as having had no effect: a
//! refused append or barrier leaves the sealed commit unresolved, and a
//! refused publication frame write parks the taken chain and revokes serving.
//! Waiting for the turn could deadlock on the serial a retained checkpoint
//! head waits for. Such work is itself the drain the owed turn serves, so
//! like checkpoint work it may take the queue slot ordinary growth leaves;
//! capacity still binds. Scheduled maintenance WAL appends stay on the
//! selected foreground turn alongside their barrier so an owed turn fails
//! pre-effect (`NotStarted`) without writing unbarriered WAL bytes.
use super::{PhysicalSchedulerAdmissionOwner, RecordSchedulerReservationDenial};
use worth_store_io_scheduler::foreground_reservation::{
    ForegroundLaneDeclaration, ForegroundLatencyEnvelope, PhysicalInstanceForegroundReservation,
};
use worth_store_io_scheduler::{
    IoSchedulerBackendCapabilityAdmission, IoSchedulerSecurityScopeAdmission,
};

impl PhysicalSchedulerAdmissionOwner {
    /// One sealed group commit's WAL frame append.
    pub(in crate::physical_runtime) fn commit_wal_append(
        &self,
        security: &IoSchedulerSecurityScopeAdmission,
        bytes: u64,
    ) -> Result<
        (
            PhysicalInstanceForegroundReservation,
            IoSchedulerBackendCapabilityAdmission,
        ),
        RecordSchedulerReservationDenial,
    > {
        let reservation = self.reserve_commit_critical(
            super::wal_append_lane(bytes),
            &self.buffered_file,
            security,
        )?;
        Ok((reservation, self.buffered_file))
    }

    /// The WAL durability barrier of a commit whose member is appended.
    pub(in crate::physical_runtime) fn commit_wal_durability_barrier(
        &self,
        security: &IoSchedulerSecurityScopeAdmission,
    ) -> Result<
        (
            PhysicalInstanceForegroundReservation,
            IoSchedulerBackendCapabilityAdmission,
        ),
        RecordSchedulerReservationDenial,
    > {
        let lane = ForegroundLaneDeclaration::filesystem_admitted_wal_barrier()
            .expect("filesystem-admitted WAL barrier is a Store-owned lane")
            .with_latency_envelope(ForegroundLatencyEnvelope::bounded_interference(
                "physical-wal-durability-barrier",
                2,
            ))
            .with_budget(super::wal_barrier_budget());
        let reservation = self.reserve_commit_critical(lane, &self.fsync, security)?;
        Ok((reservation, self.fsync))
    }

    /// One commit-critical record frame writeback (multi-page `offset > 0`
    /// frames during committed-chain root publication or post-WAL data dispatch).
    pub(in crate::physical_runtime) fn commit_record_writeback(
        &self,
        security: &IoSchedulerSecurityScopeAdmission,
        bytes: u64,
        synchronization: bool,
    ) -> Result<
        (
            PhysicalInstanceForegroundReservation,
            IoSchedulerBackendCapabilityAdmission,
        ),
        RecordSchedulerReservationDenial,
    > {
        let lane = super::record_write_lane(bytes, synchronization, false);
        let reservation = self.reserve_commit_critical(lane, &self.buffered_file, security)?;
        Ok((reservation, self.buffered_file))
    }

    pub(super) fn reserve_commit_critical(
        &self,
        lane: ForegroundLaneDeclaration,
        backend: &IoSchedulerBackendCapabilityAdmission,
        security: &IoSchedulerSecurityScopeAdmission,
    ) -> Result<PhysicalInstanceForegroundReservation, RecordSchedulerReservationDenial> {
        self.foreground
            .reserve(lane, backend, security)
            .map_err(RecordSchedulerReservationDenial::Admission)
    }
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use worth_proof::TransitionOutcome;
    use worth_store_physical_backend::FilesystemAccessPosture;

    use super::{PhysicalSchedulerAdmissionOwner, RecordSchedulerReservationDenial};
    use crate::physical_runtime::record_serving::work_semantics::RecordWorkAdmission;
    use crate::physical_runtime::{
        CheckpointMemoryLimit, FilesystemMediaAdmission, GroupCommitDelay, GroupCommitLimit,
        IdempotencyRetentionGenerations, LiveIdempotencyBindingLimit,
        PendingUnresolvedMutationLimit, PhysicalCheckpointPolicy, PhysicalDurabilityDeclaration,
        PhysicalDurabilityObservation, PhysicalIdempotencyPolicy, PhysicalRuntimeAdmission,
        PhysicalStore, PhysicalWalPolicy, PhysicalWorkCapacity, PhysicalWorkProfileDeclaration,
        RetainedWalTailLimit, WalSegmentByteLimit, WalSegmentInventoryLimit,
    };

    #[test]
    fn owed_background_turn_refuses_maintenance_wal_append_but_admits_commit_critical_work() {
        let dir = tempfile::tempdir().expect("tempdir");
        let runtime = PhysicalStore::admit(
            PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), dir.path())
                .expect("runtime root"),
        )
        .expect("physical store");
        let TransitionOutcome::Success(media) = runtime
            .try_admit_filesystem_media(FilesystemMediaAdmission::production(
                FilesystemAccessPosture::CoordinatedServiceAccount,
            ))
            .into_raw()
        else {
            panic!("media admission");
        };
        let basis = media
            .physical_durability_admission_basis()
            .expect("durability basis");
        let TransitionOutcome::Success(durability) = PhysicalDurabilityDeclaration::builder()
            .group_commit(
                GroupCommitLimit::new(NonZeroU32::new(8).unwrap()),
                GroupCommitDelay::new(NonZeroU64::new(1).unwrap()),
            )
            .wal(PhysicalWalPolicy::segmented(
                WalSegmentByteLimit::new(NonZeroU64::new(512 * 1024).unwrap()),
                WalSegmentInventoryLimit::new(NonZeroU32::new(16).unwrap()),
            ))
            .idempotency(PhysicalIdempotencyPolicy::new(
                IdempotencyRetentionGenerations::new(NonZeroU64::new(8).unwrap()),
                PendingUnresolvedMutationLimit::new(NonZeroU32::new(64).unwrap()),
                LiveIdempotencyBindingLimit::new(NonZeroU32::new(256).unwrap()),
            ))
            .checkpoint(PhysicalCheckpointPolicy::fuzzy(
                CheckpointMemoryLimit::new(NonZeroU64::new(512 * 1024).unwrap()),
                RetainedWalTailLimit::new(NonZeroU64::new(16 * 1024 * 1024).unwrap()),
            ))
            .admit(basis)
            .into_raw()
        else {
            panic!("durability admission");
        };
        let (record_work, _) = RecordWorkAdmission::install(
            PhysicalWorkProfileDeclaration::default(),
            PhysicalDurabilityObservation::new(media.runtime_identity(), &durability),
        )
        .expect("record work semantics");
        let security = record_work.scheduler_security();
        let scheduler = PhysicalSchedulerAdmissionOwner::new(
            media.record_serving_media(),
            PhysicalWorkCapacity::default(),
        )
        .expect("scheduler admission");

        scheduler.note_ready_background();
        for _ in 0..3 {
            scheduler
                .record_write(security, 4096, false, false)
                .expect("foreground dispatch before owed turn");
        }
        assert!(matches!(
            scheduler.wal_append(security, 4096),
            Err(RecordSchedulerReservationDenial::OwedBackgroundTurn)
        ));
        assert!(matches!(
            scheduler.wal_durability_barrier(security),
            Err(RecordSchedulerReservationDenial::OwedBackgroundTurn)
        ));
        assert!(matches!(
            scheduler.record_write(security, 4096, false, false),
            Err(RecordSchedulerReservationDenial::OwedBackgroundTurn)
        ));
        assert!(scheduler.commit_wal_append(security, 4096).is_ok());
        assert!(scheduler.commit_wal_durability_barrier(security).is_ok());
        assert!(scheduler
            .commit_record_writeback(security, 16_384, false)
            .is_ok());
        assert!(scheduler
            .root_publication_record_write(security, 16_384)
            .is_ok());
        assert!(scheduler.root_candidate_sync(security).is_ok());
        assert!(scheduler.root_catalog_replacement(security).is_ok());
        assert!(scheduler.root_namespace_sync(security).is_ok());

        scheduler.release_ready_background();
        assert!(scheduler.wal_append(security, 4096).is_ok());
        assert!(scheduler.wal_durability_barrier(security).is_ok());
    }
}
