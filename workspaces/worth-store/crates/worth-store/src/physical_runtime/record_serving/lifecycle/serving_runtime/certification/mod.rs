use super::ServingPhysicalRuntime;

mod durable_publication;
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
        self.certification_parts()
            .publication
            .pause_next_root_capture(stage)
    }

    pub fn certification_record_submission(
        &self,
    ) -> crate::physical_runtime::certification::CertificationPhysicalRecordSubmission {
        crate::physical_runtime::record_serving::RecordPublicationDirector::certification_submission(
            &self.certification_parts().publication,
        )
    }

    /// The next mutation to check its deadline before group seal observes
    /// `span` elapsed; a deadline inside that span proves no effect.
    pub fn certification_elapse_next_mutation_deadline(
        &self,
        span: crate::physical_runtime::PhysicalDeadlineSpan,
    ) {
        self.certification_parts()
            .publication
            .certification_elapse_next_mutation_deadline(span);
    }

    /// The checkpoint-capture envelope the next capture holds, in bytes.
    pub fn certification_checkpoint_capture_envelope_bytes(&self) -> Option<u64> {
        self.certification_parts()
            .publication
            .checkpoint_capture_envelope_bytes()
    }

    /// The standing capture reservation Serving entry funded, in bytes.
    pub fn certification_checkpoint_capture_custody_bytes(&self) -> Option<u64> {
        self.certification_parts()
            .publication
            .checkpoint_capture_custody_bytes()
    }

    pub fn certification_pending_publication_count(&self) -> usize {
        self.certification_parts()
            .publication
            .pending_publication_count()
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
        self.certification_parts()
            .publication
            .certification_holds_recovered_copy_destination(range)
    }

    /// Retained-storage bytes currently charged against the growth ceiling.
    pub fn certification_charged_growth_bytes(&self) -> u64 {
        self.certification_parts()
            .publication
            .charged_growth_bytes()
    }

    /// Limits usable candidate growth so rewrite admission can be denied one-over.
    ///
    /// `usable_growth_bytes` is the allowance after progress headroom. Headroom stays
    /// at the store default (64 KiB) so one-byte-over claims remain honest.
    pub fn certification_limit_candidate_growth_bytes(&self, usable_growth_bytes: u64) {
        self.certification_parts()
            .publication
            .limit_candidate_growth_bytes(usable_growth_bytes);
    }

    pub fn certification_pause_physical_mutation_at(
        &self,
        checkpoint: crate::physical_runtime::certification::CertificationPhysicalMutationCheckpoint,
    ) -> crate::physical_runtime::certification::CertificationPhysicalMutationPauseGate {
        self.certification_parts()
            .publication
            .pause_mutation_at_for_certification(checkpoint)
    }

    pub fn certification_physical_residency(
        &self,
    ) -> crate::physical_runtime::record_serving::PhysicalResidencyCertification {
        crate::physical_runtime::record_serving::PhysicalResidencyCertification::from_parts(
            &self.certification_parts(),
            &self.fence,
        )
    }

    pub fn certification_stale_physical_residency(
        &self,
    ) -> crate::physical_runtime::record_serving::PhysicalResidencyCertification {
        crate::physical_runtime::record_serving::PhysicalResidencyCertification::stale_from_parts(
            &self.certification_parts(),
            &self.fence,
        )
    }

    pub fn certification_begin_lifecycle_termination(&self) {
        self.certification_parts()
            .termination
            .begin_for_certification();
    }

    pub fn certification_stale_physical_work_execution(
        &self,
    ) -> crate::physical_runtime::PhysicalWorkExecution {
        let generation = self
            .certification_parts()
            .core
            .lifecycle_generation()
            .certification_predecessor();
        crate::physical_runtime::instance::PhysicalStoreWorkRuntime::execution(
            &self.certification_parts().work_runtime,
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
        self.certification_parts()
            .work_runtime
            .certification_cross_settle_physical_writes(first, second)
    }

    pub fn certification_pause_physical_command_shards_after_lock(
        &self,
    ) -> crate::physical_runtime::certification::CertificationPhysicalSubmissionPauseGate {
        self.certification_parts()
            .work_runtime
            .submission
            .pause_after_command_shard_lock_for_certification()
    }

    pub fn certification_pause_physical_execution_at(
        &self,
        checkpoint: crate::physical_runtime::certification::
            CertificationPhysicalExecutionCheckpoint,
    ) -> crate::physical_runtime::certification::CertificationPhysicalExecutionPauseGate {
        self.certification_parts()
            .work_runtime
            .executor
            .pause_at_for_certification(checkpoint)
    }

    pub fn certification_require_serving_inspection(&self) {
        self.certification_parts().work_runtime.health.revoke();
    }

    pub fn certification_fail_next_checkpoint_admission(&self) {
        self.certification_parts()
            .checkpoint
            .certification_fail_next_admission();
    }

    pub fn certification_publication_summary(
        &self,
    ) -> Result<
        crate::physical_runtime::record_serving::PhysicalRecordPublicationSummary,
        crate::physical_runtime::record_serving::RecordCanonicalObservationDenial,
    > {
        let (root, free_space) = self.certification_parts().publication.planning_snapshot();
        let allocation = self.certification_parts()
            .residency
            .ports()
            .begin_operation(
                crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope::Verification,
                std::num::NonZeroU64::new(u64::from(
                    self.certification_parts().format.declaration().page_size().bytes(),
                ))
                .expect("an admitted physical page size is nonzero"),
            )
            .map_err(|_| {
                crate::physical_runtime::record_serving::RecordCanonicalObservationDenial::ManifestUnavailable
            })?;
        let integrity_counters = self
            .certification_parts()
            .residency
            .ports()
            .resident_integrity_counter_owner();
        crate::physical_runtime::record_serving::evidence::canonical_observation::observe_runtime_topology(
            crate::physical_runtime::record_serving::evidence::canonical_observation::RuntimeTopologySource {
                allocation: &allocation,
                media: self.certification_parts().work_runtime.executor.record_serving_media(),
                frame_load: self.certification_parts().residency.ports(),
                format: self.certification_parts().format,
                access: self.certification_parts().access,
                root: &root,
                free_space: &free_space,
                lifecycle: self.certification_parts().core.lifecycle_state(),
                integrity_counters: integrity_counters.as_ref(),
            },
        )
    }

    pub fn certification_frame_port_observer(
        &self,
    ) -> crate::physical_runtime::record_serving::FramePortCounterObserver {
        self.certification_parts().residency.ports().observer()
    }

    pub fn certification_reject_next_candidate_publication_after_physical_write(&self) {
        self.certification_parts()
            .residency
            .ports()
            .reject_next_candidate_publication();
    }

    pub fn certification_fail_next_wal_member_before_effect(&self) {
        self.certification_parts()
            .publication
            .fail_next_wal_member_before_effect();
    }

    /// Fails the next checkpoint write of a committed frame before its effect.
    pub fn certification_fail_next_committed_frame_write(&self) {
        self.certification_parts()
            .publication
            .fail_next_committed_frame_write();
    }

    /// Frames a failed checkpoint collapse parked resident.
    pub fn certification_unpublished_committed_frames(&self) -> usize {
        self.certification_parts()
            .publication
            .unpublished_committed_frames()
    }

    pub fn certification_reject_next_candidate_retention_before_effect(&self) {
        self.certification_parts()
            .residency
            .ports()
            .reject_next_candidate_retention();
    }
}
