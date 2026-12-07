//! Releases a command whose capacity lease was dropped without settlement.
use super::PhysicalSubmissionState;
use crate::physical_runtime::PhysicalWorkIdentity;

impl PhysicalSubmissionState {
    pub(super) fn release_abandoned(&self, identity: PhysicalWorkIdentity) {
        let Some(released) = self.commands.release(identity) else {
            return;
        };
        self.release_capacity(released.scope_members, released.semantic_bytes);
        self.accounting
            .record_terminal(released.operation, released.pressure);
        if matches!(
            released.stage,
            crate::physical_runtime::PhysicalWorkTerminalStage::Dispatched
                | crate::physical_runtime::PhysicalWorkTerminalStage::Settling
        ) {
            self.terminal_ledger.record(
                crate::physical_runtime::work::PhysicalWorkTerminalEvent::AbandonedAfterDispatch(
                    identity,
                ),
            );
        } else {
            self.terminal_ledger.record(
                crate::physical_runtime::work::PhysicalWorkTerminalEvent::ReleasedBeforeDispatch {
                    identity,
                    consumer: released.consumer,
                },
            );
        }
    }
}
