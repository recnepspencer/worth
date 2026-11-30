//! The composed world over a real durable medium, whose checkpoints are
//! captured, filed and acknowledged through the public durability authority.
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_relational::facade::durability::{
    RecoveryVerificationMode, RelationalCheckpointArtifactPolicy, RelationalDurableColdSource,
    RelationalNativeCheckpoint,
};
use worth_testkit_relational::durable_medium::TestDurableMedium;

use super::World;

impl World {
    /// The named world over a medium of its own.
    pub fn durable() -> Self {
        Self::with_member_names(true, Some(TestDurableMedium::new()))
    }

    /// This world recovered from its medium alone, as after a crash.
    pub fn reopened(&self) -> Self {
        let medium = self.medium.clone().expect("a durable world");
        let mut world = Self::with_member_names(true, Some(medium.clone()));
        let execution = ExecutionRequest::serial(&self.host);
        let plan = world
            .runtime
            .durability()
            .recovery_plan_from_source(
                &execution,
                medium.recovery_source(),
                RecoveryVerificationMode::NormalRecoveryVerification,
            )
            .unwrap();
        world
            .runtime
            .durability_recovery()
            .recover(&execution, plan)
            .unwrap();
        world
    }

    pub fn capture_checkpoint(&self) -> RelationalNativeCheckpoint {
        let source: Arc<dyn RelationalDurableColdSource> =
            self.medium.as_ref().expect("a durable world").clone();
        let execution = ExecutionRequest::serial(&self.host);
        self.runtime
            .durability_authority()
            .native_checkpoint_with_policy(
                &execution,
                execution.allocation_policy(),
                RelationalCheckpointArtifactPolicy::ExternalMembers {
                    current_members: &[],
                    source: Some(source),
                },
            )
            .unwrap()
    }

    /// Captures this world to its medium and acknowledges the checkpoint, so
    /// every branch reads the new checkpoint's pages.
    pub fn acknowledge_checkpoint(&self) {
        self.acknowledge_captured_checkpoint(self.capture_checkpoint());
    }

    pub fn acknowledge_captured_checkpoint(&self, checkpoint: RelationalNativeCheckpoint) {
        let medium = self.medium.as_ref().expect("a durable world");
        let execution = ExecutionRequest::serial(&self.host);
        medium.file_checkpoint(checkpoint.clone());
        execution
            .run_native_with_checkpoint(|context| {
                checkpoint.acknowledge_selected(&execution, context)
            })
            .unwrap()
            .0
            .unwrap();
    }
}
