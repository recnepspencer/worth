use super::PhysicalSchedulerAdmissionOwner;
use worth_store_io_scheduler::IoSchedulerBackendCapabilityAdmission;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalWalReclamationSchedulerAdmissionDenial {
    Foreground(
        worth_store_io_scheduler::foreground_reservation::PhysicalInstanceForegroundAdmissionDenial,
    ),
    /// The instance permit gate refused the turn before any effect.
    Executor(crate::physical_runtime::executor::ExecutorRefusal),
    Background(worth_store_io_scheduler::BackgroundPacingDenial),
}

impl PhysicalSchedulerAdmissionOwner {
    pub(in crate::physical_runtime) fn wal_reclamation_background(
        &self,
        security: &worth_store_io_scheduler::IoSchedulerSecurityScopeAdmission,
        bytes: u64,
        foreground_pressure_events: u64,
    ) -> Result<
        (
            worth_store_io_scheduler::BackgroundPacingOutcome,
            IoSchedulerBackendCapabilityAdmission,
            worth_foundational::FoundationalPolicyAdmissionReceipt,
            worth_store_io_scheduler::foreground_reservation::PhysicalInstanceForegroundCapacityLease,
        ),
        PhysicalWalReclamationSchedulerAdmissionDenial,
    >{
        let preservation = worth_store_io_scheduler::foreground_reservation::
            ForegroundLaneDeclaration::filesystem_admitted_wal_barrier()
            .expect("filesystem-admitted reclamation preservation is a Store-owned lane")
            .with_latency_envelope(
                worth_store_io_scheduler::foreground_reservation::ForegroundLatencyEnvelope::
                    bounded_interference("wal-reclamation-foreground-preservation", 2),
            )
            .with_budget(super::capacity::reclamation_quantum_budget(bytes));
        let preservation = self
            .reserve_background_preservation(preservation, security)
            .map_err(|denial| match denial {
                super::RecordSchedulerReservationDenial::Admission(cause) => {
                    PhysicalWalReclamationSchedulerAdmissionDenial::Foreground(cause)
                }
                super::RecordSchedulerReservationDenial::Executor(refusal) => {
                    PhysicalWalReclamationSchedulerAdmissionDenial::Executor(refusal)
                }
            })?;
        let (foreground_receipt, foreground_capacity) = preservation.into_parts();

        let budget = wal_reclamation_background_budget(bytes);
        let idle = super::capacity::background_idle_for_held_quantum(
            self.capacity_snapshot().available(),
            super::capacity::reclamation_quantum_budget(bytes),
        );
        let pressure = worth_store_io_scheduler::BackgroundIoPressureShape::
            filesystem_admitted_checkpoint_flush()
            .requesting(budget);
        let policy =
            crate::physical_runtime::record_serving::admit_wal_reclamation_background_policy(
                budget,
            );
        let capacity = match worth_store_io_scheduler::admit_background_capacity(
            worth_store_io_scheduler::BackgroundCapacityAdmissionRequest::new(
                pressure,
                &foreground_receipt,
                &self.fsync,
                policy.clone(),
            )
            .with_idle_available(idle)
            .with_policy_admitted(budget)
            .with_debt_limit(budget),
        ) {
            Ok(capacity) => capacity,
            Err(denial) => {
                drop(foreground_capacity);
                return Err(PhysicalWalReclamationSchedulerAdmissionDenial::Background(
                    denial,
                ));
            }
        };
        let pacing = worth_store_io_scheduler::admit_background_pacing(
            worth_store_io_scheduler::BackgroundIdleCapacityLeaseRequest::new(capacity)
                .with_foreground_pressure_events(foreground_pressure_events),
        );
        Ok((pacing, self.fsync, policy, foreground_capacity))
    }
}

fn wal_reclamation_background_budget(
    bytes: u64,
) -> worth_store_io_scheduler::BackgroundResourceBudget {
    use worth_store_io_scheduler::{
        BandwidthToken, QueueSlot, ReclaimPermit, SyncDebt, WorkerPermit,
    };
    worth_store_io_scheduler::BackgroundResourceBudget::new()
        .with_queue_slots(QueueSlot::new(1).expect("one WAL reclamation is nonzero"))
        .with_bandwidth(BandwidthToken::bytes(bytes).expect("a WAL artifact is nonempty"))
        .with_sync_debt(SyncDebt::units(1).expect("one namespace mutation is nonzero"))
        .with_worker_permits(WorkerPermit::new(1).expect("one reclamation worker is nonzero"))
        .with_reclaim_permits(ReclaimPermit::new(1).expect("one reclaim permit is nonzero"))
}
