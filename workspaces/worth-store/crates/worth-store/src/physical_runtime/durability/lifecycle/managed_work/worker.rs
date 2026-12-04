use super::*;
use crate::physical_runtime::{
    durability::mutation::PhysicalMutationAttempt, AnchoredRecordStepSettlementFailure,
};

pub(super) fn run_worker(
    owner: Weak<PhysicalMutationRuntimeOwner>,
    attempt: Arc<PhysicalMutationAttempt>,
    prepared: PreparedPhysicalMutation,
) {
    let mut settlement = WorkerSettlement {
        owner,
        attempt,
        armed: true,
        reporting: false,
    };
    settlement.run(prepared);
    settlement.armed = false;
}

struct WorkerSettlement {
    owner: Weak<PhysicalMutationRuntimeOwner>,
    attempt: Arc<PhysicalMutationAttempt>,
    armed: bool,
    reporting: bool,
}

impl WorkerSettlement {
    fn run(&mut self, prepared: PreparedPhysicalMutation) {
        let owner = self.owner.upgrade();
        let director = owner.as_ref().and_then(|owner| owner.director.upgrade());
        let terminal = match (&owner, director) {
            (Some(owner), Some(director)) => {
                owner
                    .yieldpoint
                    .pause(super::super::PhysicalMutationCheckpoint::BeforeEffectCutover);
                director.execute_managed_mutation(prepared, &self.attempt)
            }
            _ => self.indeterminate(PhysicalMutationIndeterminateStage::RuntimeUnavailable),
        };
        self.attempt.install_terminal(terminal.clone());
        if let Some(owner) = owner {
            owner
                .yieldpoint
                .pause(super::super::PhysicalMutationCheckpoint::BeforeTerminalFinalization);
            self.reporting = true;
            owner.record_terminal(&self.attempt, terminal, false);
        } else {
            self.finish(
                &terminal,
                AnchoredRecordStepSettlementFailure::WorkerUnavailable,
            );
        }
    }

    fn indeterminate(
        &self,
        stage: PhysicalMutationIndeterminateStage,
    ) -> PhysicalMutationTerminalFact {
        PhysicalMutationTerminalFact::Indeterminate(IndeterminatePhysicalMutation::possible_effect(
            self.attempt.identity(),
            self.attempt.idempotency_identity(),
            self.attempt.fingerprint(),
            stage,
            0,
        ))
    }

    fn finish(
        &self,
        terminal: &PhysicalMutationTerminalFact,
        cause: AnchoredRecordStepSettlementFailure,
    ) {
        self.attempt.finish_anchored_step(terminal, Some(cause));
        self.attempt.publish_terminal();
    }
}

impl Drop for WorkerSettlement {
    fn drop(&mut self) {
        if !self.armed || self.attempt.visible_terminal_fact().is_some() {
            return;
        }
        let retained = self.attempt.retained_physical_fact();
        let terminal = retained.unwrap_or_else(|| {
            self.indeterminate(PhysicalMutationIndeterminateStage::WorkerPanicked)
        });
        // Install the fact before running any ancillary settlement.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.attempt.install_terminal(terminal.clone());
            if !self.reporting
                && let Some(owner) = self.owner.upgrade()
            {
                owner.record_terminal(&self.attempt, terminal.clone(), true);
            } else {
                self.attempt.finish_anchored_step(
                    &terminal,
                    Some(AnchoredRecordStepSettlementFailure::TerminalSettlementPanicked),
                );
            }
        }));
        if self.attempt.visible_terminal_fact().is_none() {
            // Visibility wakes attempt waiters before notifying the optional journal.
            let _ = catch_unwind(AssertUnwindSafe(|| self.attempt.publish_terminal()));
        }
    }
}
