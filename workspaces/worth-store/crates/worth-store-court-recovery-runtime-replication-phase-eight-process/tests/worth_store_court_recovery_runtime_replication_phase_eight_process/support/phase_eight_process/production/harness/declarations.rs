pub(crate) use std::path::Path;

pub(crate) use tempfile::TempDir;
pub(crate) use worth_store_recovery_runtime::RecoveryReportEnvelope;

pub(crate) use crate::production::fate_markers::IndexedRecoveryFate;
pub(crate) use {crate::history, crate::phase_eight_process::comparison};

pub(crate) use crate::history::schedule::in_flight_mutation::MutationCrashWorkload;
pub(crate) use crate::process::support::production_harness::run_recovery_with_profile;
pub(crate) use {
    crate::process::support::production_harness::assert_child_succeeded,
    crate::process::support::production_harness::spawn_recovery_at_yieldpoint,
    crate::process::support::production_harness::spawn_recovery_at_yieldpoint_with_deadline,
};
pub(crate) use {
    crate::production::harness::markers::RecoveryFateMarker,
    crate::production::harness::markers::RecoveryRuntimeMarker,
};

pub(crate) const C8_RECOVERY_MEMORY_BUDGET_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) struct ProcessWorld {
    pub(crate) parent: TempDir,
    pub(crate) writer: crate::process::support::history::lifecycle::KilledProductionWriter,
}

pub(crate) struct RuntimeProcess {
    pub(crate) process_id: u32,
    pub(crate) marker: RecoveryRuntimeMarker,
    pub(crate) fates: RecoveryFateMarker,
    pub(crate) indexed_fates: Vec<IndexedRecoveryFate>,
    pub(crate) report: RecoveryReportEnvelope,
}

impl ProcessWorld {
    pub(crate) fn start_mutation_crash(
        stage: &'static str,
        workload: MutationCrashWorkload,
        schedule_seed: u64,
        perturbation_seed: u64,
    ) -> Self {
        let parent = tempfile::tempdir().expect("C8 mutation-crash process parent");
        let writer =
            crate::process::support::history::mutation_writer::launch_killed_mutation_writer(
                parent.path(),
                stage,
                workload,
                schedule_seed,
                perturbation_seed,
            )
            .expect("production writer must leave a killed mutation root");
        Self { parent, writer }
    }

    pub(crate) fn start_capacity_transition_crash(
        schedule_seed: u64,
        perturbation_seed: u64,
    ) -> Self {
        let parent = tempfile::tempdir().expect("C8 capacity-transition process parent");
        let writer = crate::process::support::history::mutation_writer::launch_killed_mutation_writer_with_operation_count(
            parent.path(),
            "during-root-publication",
            crate::history::schedule::in_flight_mutation::MutationCrashWorkload::CapacityTransition,
            schedule_seed,
            perturbation_seed,
            crate::history::DEFAULT_OPERATION_COUNT,
        )
        .expect("production writer must leave a killed capacity-transition root");
        Self { parent, writer }
    }

    pub(crate) fn start(stage: &str, schedule_seed: u64, perturbation_seed: u64) -> Self {
        let parent = tempfile::tempdir().expect("Phase 8 process parent");
        let writer =
            crate::process::support::history::checkpoint_writer::launch_killed_production_writer(
                parent.path(),
                stage,
                schedule_seed,
                perturbation_seed,
            )
            .expect("production writer must leave a killed persisted root");
        Self { parent, writer }
    }

    pub(crate) fn start_with_operation_count(
        stage: &str,
        schedule_seed: u64,
        perturbation_seed: u64,
        operation_count: usize,
    ) -> Self {
        let parent = tempfile::tempdir().expect("Phase 8 process parent");
        let writer = crate::process::support::history::checkpoint_writer::launch_killed_production_writer_with_operation_count(
            parent.path(),
            stage,
            schedule_seed,
            perturbation_seed,
            operation_count,
        )
        .expect("production writer must leave a killed persisted root");
        Self { parent, writer }
    }

    pub(crate) fn start_durable_unacknowledged(schedule_seed: u64, perturbation_seed: u64) -> Self {
        Self::start_durable_unacknowledged_with_operation_count(
            schedule_seed,
            perturbation_seed,
            crate::history::DEFAULT_OPERATION_COUNT,
        )
    }

    pub(crate) fn start_durable_unacknowledged_with_operation_count(
        schedule_seed: u64,
        perturbation_seed: u64,
        operation_count: usize,
    ) -> Self {
        let parent = tempfile::tempdir().expect("Phase 8 durable-unacknowledged parent");
        let writer = crate::process::support::history::durable_before_ack_writer::launch_killed_durable_unacknowledged_writer_with_operation_count(
            parent.path(),
            schedule_seed,
            perturbation_seed,
            operation_count,
        )
        .unwrap_or_else(|error| panic!("durable-before-ack writer fixture failed: {error}"));
        Self { parent, writer }
    }

    pub(crate) fn start_cleanup_world_with_operation_count(
        schedule_seed: u64,
        perturbation_seed: u64,
        operation_count: usize,
    ) -> Self {
        let parent = tempfile::tempdir().expect("Phase 8 cleanup-rotation parent");
        let writer = crate::process::support::history::cleanup_rotation_writer::launch_killed_cleanup_writer_with_operation_count(
            parent.path(),
            schedule_seed,
            perturbation_seed,
            operation_count,
        )
        .unwrap_or_else(|error| panic!("cleanup-rotation writer fixture failed: {error}"));
        Self { parent, writer }
    }

    pub(crate) fn recover(&self, name: &str) -> RuntimeProcess {
        self.recover_root(&self.writer.root, name)
    }

    pub(crate) fn recover_root(&self, root: &Path, name: &str) -> RuntimeProcess {
        self.recover_root_with_profile(root, name, "c8-phase2-admission-v2")
    }

    pub(crate) fn recover_root_with_profile(
        &self,
        root: &Path,
        name: &str,
        profile: &str,
    ) -> RuntimeProcess {
        crate::phase_eight_process::production::harness::recovery::recover_root_with_profile(
            self, root, name, profile,
        )
    }

    pub(crate) fn parent_history(
        &self,
    ) -> crate::phase_eight_process::history::physical_history::ParentPhysicalHistory {
        self.parent_history_root(&self.writer.root)
    }

    pub(crate) fn parent_history_root(
        &self,
        root: &Path,
    ) -> crate::phase_eight_process::history::physical_history::ParentPhysicalHistory {
        crate::phase_eight_process::history::physical_history::ParentPhysicalHistory::capture(
            root,
            &self.writer.expected,
        )
        .expect("capture parent history")
    }

    pub(crate) fn parent_history_after_recovery(
        &self,
        root: &Path,
    ) -> crate::phase_eight_process::history::physical_history::ParentPhysicalHistory {
        crate::phase_eight_process::history::physical_history::ParentPhysicalHistory::capture_with_unresolved_record(root, &self.writer.expected)
            .expect("capture parent history after recovery")
    }

    pub(crate) fn require_cleanup_candidate(&self) -> Result<(), String> {
        crate::phase_eight_process::history::parent_oracle::cleanup_candidate::capture(
            &self.writer.root,
        )
        .map(|_| ())
    }

    pub(crate) fn cleanup_candidate(
        &self,
        root: &Path,
    ) -> Result<crate::phase_eight_process::history::parent_oracle::cleanup_candidate::CleanupCandidateProof, String>{
        crate::phase_eight_process::history::parent_oracle::cleanup_candidate::capture(root)
    }

    pub(crate) fn verify_cleanup_transition(
        &self,
        root: &Path,
        before: &crate::phase_eight_process::history::parent_oracle::cleanup_candidate::CleanupCandidateProof,
    ) -> Result<crate::phase_eight_process::history::parent_oracle::cleanup_candidate::CleanupTransitionProof, String>{
        crate::phase_eight_process::history::parent_oracle::cleanup_candidate::verify_removed_covered(root, before)
    }

    pub(crate) fn verify_cleanup_preserved(
        &self,
        root: &Path,
        before: &crate::phase_eight_process::history::parent_oracle::cleanup_candidate::CleanupCandidateProof,
    ) -> Result<(), String> {
        crate::phase_eight_process::history::parent_oracle::cleanup_candidate::verify_preserved(
            root, before,
        )
    }

    pub(crate) fn parent_path(&self) -> &Path {
        self.parent.path()
    }
}

pub(crate) fn assert_recovered_frontier(
    runtime: &RuntimeProcess,
    history: &crate::phase_eight_process::history::physical_history::ParentPhysicalHistory,
    memory_budget_bytes: u64,
) {
    assert_eq!(
        runtime.report.outcome(),
        worth_store_recovery_runtime::RecoveryReportOutcome::Recovered
    );
    assert!(runtime.fates.acknowledged > 0);
    crate::phase_eight_process::comparison::assert_runtime_matches_history(
        &runtime.report,
        history,
        memory_budget_bytes,
    );
}
