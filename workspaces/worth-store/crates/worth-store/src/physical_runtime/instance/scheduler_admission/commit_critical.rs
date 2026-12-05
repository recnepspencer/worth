//! Foreground work that neither takes nor waits on a dispatch-selection turn.
//!
//! A commit's WAL frame append runs after its group sealed, its WAL
//! durability barrier after that append took effect, and root publication
//! holding the committed-publication serial, which a checkpoint's pre-drain
//! needs. None can be refused for an owed background turn as having had no
//! effect: a refused append or barrier leaves the sealed commit unresolved,
//! and a refused publication frame write parks the taken chain and revokes
//! serving. Waiting for the turn could deadlock on the serial a retained
//! checkpoint head waits for. Such work is itself the drain the owed turn
//! serves, so like checkpoint work it may take the queue slot ordinary growth
//! leaves; capacity still binds. Scheduled maintenance frames share the WAL
//! frame lane.
use super::{PhysicalSchedulerAdmissionOwner, RecordSchedulerReservationDenial};
use worth_store_io_scheduler::foreground_reservation::{
    ForegroundLaneDeclaration, ForegroundLatencyEnvelope, PhysicalInstanceForegroundReservation,
};
use worth_store_io_scheduler::{
    IoSchedulerBackendCapabilityAdmission, IoSchedulerSecurityScopeAdmission,
};

impl PhysicalSchedulerAdmissionOwner {
    /// One WAL frame append.
    pub(in crate::physical_runtime) fn wal_append(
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
        let lane = ForegroundLaneDeclaration::commit_critical_wal_append()
            .with_latency_envelope(ForegroundLatencyEnvelope::bounded_interference(
                "physical-wal-append",
                2,
            ))
            .with_budget(super::wal_append_budget(bytes));
        let reservation = self.reserve_commit_critical(lane, &self.buffered_file, security)?;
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
