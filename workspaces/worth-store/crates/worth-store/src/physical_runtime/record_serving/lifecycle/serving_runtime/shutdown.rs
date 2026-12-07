//! Termination of the serving incarnation and its scrub registration.
use super::super::super::ServingShutdownOutcome;
use super::ServingPhysicalRuntime;
use crate::physical_runtime::{AbortedRuntime, ClosedRuntime};

impl ServingPhysicalRuntime {
    pub fn close(self) -> ServingShutdownOutcome<ClosedRuntime> {
        self.close_plan().execute().into_shutdown()
    }

    pub fn close_plan(self) -> crate::physical_runtime::PhysicalStoreClosePlan {
        drop(self.scrub);
        crate::physical_runtime::PhysicalStoreClosePlan::new(self.parts)
    }

    pub fn abort(self) -> ServingShutdownOutcome<AbortedRuntime> {
        self.abort_with_evidence().into_shutdown()
    }

    pub fn abort_with_evidence(self) -> crate::physical_runtime::PhysicalStoreAbortOutcome {
        drop(self.scrub);
        crate::physical_runtime::PhysicalStoreAbortOutcome::execute(self.parts)
    }
}

#[cfg(test)]
mod executor_tests;
