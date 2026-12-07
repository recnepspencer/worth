use super::ServingPhysicalRuntime;

mod durable_publication;
mod rebuild;
mod release_head;
mod retirement;
pub use retirement::CertificationRetirementPause;
mod cutover;
mod root_completion;
mod tier_epoch;
mod wal_durable;

impl ServingPhysicalRuntime {
    pub fn certification_pause_next_read_root_capture(
        &self,
        stage: crate::physical_runtime::certification::CertificationReadRootCaptureStage,
    ) -> crate::physical_runtime::certification::CertificationReadRootCapturePauseGate {
        self.parts.publication.pause_next_root_capture(stage)
    }

    pub fn certification_record_submission(
        &self,
    ) -> crate::physical_runtime::certification::CertificationPhysicalRecordSubmission {
        crate::physical_runtime::record_serving::RecordPublicationDirector::certification_submission(
            &self.parts.publication,
        )
    }

    /// The next mutation to check its deadline before group seal observes
    /// `span` elapsed; a deadline inside that span proves no effect.
    pub fn certification_elapse_next_mutation_deadline(
        &self,
        span: crate::physical_runtime::PhysicalDeadlineSpan,
    ) {
        self.parts
            .publication
            .certification_elapse_next_mutation_deadline(span);
    }

    /// The checkpoint-capture envelope the next capture holds, in bytes.
    pub fn certification_checkpoint_capture_envelope_bytes(&self) -> Option<u64> {
        self.parts.publication.checkpoint_capture_envelope_bytes()
    }

    /// The standing capture reservation Serving entry funded, in bytes.
    pub fn certification_checkpoint_capture_custody_bytes(&self) -> Option<u64> {
        self.parts.publication.checkpoint_capture_custody_bytes()
    }

    pub fn certification_pending_publication_count(&self) -> usize {
        self.parts.publication.pending_publication_count()
    }

    /// Reports an exact recovered copy hold: either deferred before allocator
    /// exposure or installed as a private allocator reservation.
    pub fn certification_holds_recovered_copy_destination(
        &self,
        arena: u64,
        offset: u64,
        length: u64,
    ) -> bool {
        let Some(arena) = worth_store_physical_format::ExtentArenaId::new(arena) else {
            return false;
        };
        let Some(range) = worth_store_physical_format::ExtentArenaRange::new(arena, offset, length)
        else {
            return false;
        };
        self.parts
            .publication
            .certification_holds_recovered_copy_destination(range)
    }

    /// Retained-storage bytes currently charged against the growth ceiling.
    pub fn certification_charged_growth_bytes(&self) -> u64 {
        self.parts.publication.charged_growth_bytes()
    }

    /// Limits usable candidate growth so rewrite admission can be denied one-over.
    ///
    /// `usable_growth_bytes` is the allowance after progress headroom. Headroom stays
    /// at the store default (64 KiB) so one-byte-over claims remain honest.
    pub fn certification_limit_candidate_growth_bytes(&self, usable_growth_bytes: u64) {
        self.parts
            .publication
            .limit_candidate_growth_bytes(usable_growth_bytes);
    }

    pub fn certification_pause_physical_mutation_at(
        &self,
        checkpoint: crate::physical_runtime::certification::CertificationPhysicalMutationCheckpoint,
    ) -> crate::physical_runtime::certification::CertificationPhysicalMutationPauseGate {
        self.parts
            .publication
            .pause_mutation_at_for_certification(checkpoint)
    }

    pub fn certification_physical_residency(
        &self,
    ) -> crate::physical_runtime::record_serving::PhysicalResidencyCertification {
        crate::physical_runtime::record_serving::PhysicalResidencyCertification::from_parts(
            &self.parts,
        )
    }

    pub fn certification_stale_physical_residency(
        &self,
    ) -> crate::physical_runtime::record_serving::PhysicalResidencyCertification {
        crate::physical_runtime::record_serving::PhysicalResidencyCertification::stale_from_parts(
            &self.parts,
        )
    }

    pub fn certification_begin_lifecycle_termination(&self) {
        self.parts.termination.begin_for_certification();
    }

    pub fn certification_stale_physical_work_execution(
        &self,
    ) -> crate::physical_runtime::PhysicalWorkExecution {
        let generation = self
            .parts
            .core
            .lifecycle_generation()
            .certification_predecessor();
        crate::physical_runtime::instance::PhysicalStoreWorkRuntime::execution(
            &self.parts.work_runtime,
            generation,
        )
    }

    pub fn certification_cross_settle_physical_writes(
        &self,
        first: crate::physical_runtime::PhysicalExecutorCommand,
        second: crate::physical_runtime::PhysicalExecutorCommand,
    ) -> Result<
        [crate::physical_runtime::PhysicalWorkEffectFate; 2],
        crate::physical_runtime::PhysicalWorkPreEffectDenial,
    > {
        self.parts
            .work_runtime
            .certification_cross_settle_physical_writes(first, second)
    }

    pub fn certification_pause_physical_command_shards_after_lock(
        &self,
    ) -> crate::physical_runtime::certification::CertificationPhysicalSubmissionPauseGate {
        self.parts
            .work_runtime
            .submission
            .pause_after_command_shard_lock_for_certification()
    }

    pub fn certification_pause_physical_execution_at(
        &self,
        checkpoint: crate::physical_runtime::certification::
            CertificationPhysicalExecutionCheckpoint,
    ) -> crate::physical_runtime::certification::CertificationPhysicalExecutionPauseGate {
        self.parts
            .work_runtime
            .executor
            .pause_at_for_certification(checkpoint)
    }

    pub fn certification_require_serving_inspection(&self) {
        self.parts.work_runtime.health.revoke();
    }

    /// Drive one checkpoint attempt through the production work port.
    /// Foreground pressure yields before a media effect and keeps the owed turn.
    pub fn certification_checkpoint_work_yields_for_foreground_pressure(&self) -> bool {
        self.parts
            .checkpoint
            .certification_checkpoint_under_pressure(1)
    }

    /// Drive one reclamation attempt through the production work port.
    pub fn certification_reclamation_work_yields_for_foreground_pressure(&self) -> bool {
        self.parts
            .checkpoint
            .certification_reclamation_under_pressure(1)
    }

    /// A quiet foreground admits the reclamation quantum through the work port.
    pub fn certification_reclamation_work_admits_when_foreground_is_idle(&self) -> bool {
        !self
            .parts
            .checkpoint
            .certification_reclamation_under_pressure(0)
    }

    pub fn certification_fail_next_checkpoint_admission(&self) {
        self.parts.checkpoint.certification_fail_next_admission();
    }

    /// Exercise the production blob scheduler path with a quantum that cannot
    /// fit the admitted Store work capacity, before any physical effect.
    pub fn certification_reject_oversized_blob_ingest_quantum(&self) -> bool {
        self.parts
            .scheduler_admission
            .blob_ingest_background(self.parts.record_work.scheduler_security(), u64::MAX, 0)
            .is_err()
    }

    /// A failed synchronous reclaim frame must not retain a fairness head.
    pub fn certification_reject_oversized_blob_reclaim_quantum(&self) -> bool {
        self.parts
            .scheduler_admission
            .blob_reclaim_background(self.parts.record_work.scheduler_security(), u64::MAX, 0)
            .is_err()
    }

    /// Exercise the real bounded reclaim producer under a caller-held
    /// foreground capacity reservation, without fabricating an executor fact.
    pub fn certification_blob_reclaim_quantum_denied_by_capacity(&self, bytes: u64) -> bool {
        matches!(
            self.parts.scheduler_admission.blob_reclaim_background(
                self.parts.record_work.scheduler_security(),
                bytes,
                0,
            ),
            Err(crate::physical_runtime::PhysicalSchedulerDenial::BackgroundCapacity(_))
                | Err(
                    crate::physical_runtime::PhysicalSchedulerDenial::BackgroundPacing(
                        worth_store_io_scheduler::BackgroundPacingDenial::InsufficientIdleCapacity(
                            _
                        )
                    )
                )
        )
    }

    pub fn certification_publication_summary(
        &self,
    ) -> Result<
        crate::physical_runtime::record_serving::PhysicalRecordPublicationSummary,
        crate::physical_runtime::record_serving::RecordCanonicalObservationDenial,
    > {
        let (root, free_space) = self.parts.publication.planning_snapshot();
        let allocation = self
            .parts
            .residency
            .ports()
            .begin_operation(
                worth_store_buffer_pool::PhysicalOperationAllocationScope::Verification,
                std::num::NonZeroU64::new(u64::from(
                    self.parts.format.declaration().page_size().bytes(),
                ))
                .expect("an admitted physical page size is nonzero"),
            )
            .map_err(|_| {
                crate::physical_runtime::record_serving::RecordCanonicalObservationDenial::ManifestUnavailable
            })?;
        let integrity_counters = self
            .parts
            .residency
            .ports()
            .resident_integrity_counter_owner();
        crate::physical_runtime::record_serving::evidence::canonical_observation::observe_runtime_topology(
            crate::physical_runtime::record_serving::evidence::canonical_observation::RuntimeTopologySource {
                allocation: &allocation,
                media: self.parts.work_runtime.executor.record_serving_media(),
                frame_load: self.parts.residency.ports().loader(),
                format: self.parts.format,
                access: self.parts.access,
                root: &root,
                free_space: &free_space,
                lifecycle: self.parts.core.lifecycle_state(),
                integrity_counters: integrity_counters.as_ref(),
            },
        )
    }

    pub fn certification_frame_port_observer(
        &self,
    ) -> crate::physical_runtime::record_serving::FramePortCounterObserver {
        self.parts.residency.ports().observer()
    }

    pub fn certification_reject_next_candidate_publication_after_physical_write(&self) {
        self.parts
            .residency
            .ports()
            .reject_next_candidate_publication();
    }

    pub fn certification_fail_next_wal_member_before_effect(&self) {
        self.parts.publication.fail_next_wal_member_before_effect();
    }

    /// Fails the next checkpoint write of a committed frame before its effect.
    pub fn certification_fail_next_committed_frame_write(&self) {
        self.parts.publication.fail_next_committed_frame_write();
    }

    /// Frames a failed checkpoint collapse parked resident.
    pub fn certification_unpublished_committed_frames(&self) -> usize {
        self.parts.publication.unpublished_committed_frames()
    }

    pub fn certification_reject_next_candidate_retention_before_effect(&self) {
        self.parts
            .residency
            .ports()
            .reject_next_candidate_retention();
    }
}
