use super::{
    PhysicalCheckpointHandle, PhysicalCheckpointRequest, PhysicalCheckpointStartOutcome,
    PhysicalCheckpointStartStale, PhysicalCheckpointSubmission,
};
use std::sync::Arc;
use worth_proof::TransitionOutcome;

impl PhysicalCheckpointSubmission {
    pub(in crate::physical_runtime) fn fenced(
        mut self,
        fence: &Arc<crate::physical_runtime::shutdown::ShutdownFence>,
    ) -> Self {
        self.fence = Some(fence.clone());
        self
    }

    fn enter(
        &self,
    ) -> Result<
        Option<crate::physical_runtime::shutdown::InFlightOpGuard<'_>>,
        crate::physical_runtime::ShutdownFenceDenial,
    > {
        self.fence
            .as_ref()
            .map(|fence| fence.enter_op())
            .transpose()
    }

    pub fn start_with_interruption_view(
        &self,
        request: PhysicalCheckpointRequest,
        interruption: worth_execution::ExecutionInterruptionView,
    ) -> PhysicalCheckpointStartOutcome {
        let Ok(_operation) = self.enter() else {
            return TransitionOutcome::stale(PhysicalCheckpointStartStale::RuntimeClosing).into();
        };
        let Some(owner) = self.owner.upgrade() else {
            return TransitionOutcome::stale(PhysicalCheckpointStartStale::RuntimeClosing).into();
        };
        owner.start(request, Some(Arc::new(interruption)))
    }

    /// A checkpoint that observes the caller's cancellation and deadline
    /// when `interruption` is present (a maintenance step or a publication
    /// funding it on the caller's behalf).
    pub(in crate::physical_runtime) fn start_observing(
        &self,
        request: PhysicalCheckpointRequest,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> PhysicalCheckpointStartOutcome {
        let Ok(_operation) = self.enter() else {
            return TransitionOutcome::stale(PhysicalCheckpointStartStale::RuntimeClosing).into();
        };
        let Some(owner) = self.owner.upgrade() else {
            return TransitionOutcome::stale(PhysicalCheckpointStartStale::RuntimeClosing).into();
        };
        owner.start(request, interruption)
    }

    /// Observe the physical capture blocking a competing submission.
    pub(in crate::physical_runtime) fn active_capture(&self) -> Option<PhysicalCheckpointHandle> {
        let _operation = self.enter().ok()?;
        let owner = self.owner.upgrade()?;
        let lifecycle = owner.state();
        if lifecycle.current_terminal {
            return None;
        }
        lifecycle
            .current
            .as_ref()
            .map(PhysicalCheckpointHandle::new)
    }

    pub fn start(&self, request: PhysicalCheckpointRequest) -> PhysicalCheckpointStartOutcome {
        let Ok(_operation) = self.enter() else {
            return TransitionOutcome::stale(PhysicalCheckpointStartStale::RuntimeClosing).into();
        };
        let Some(owner) = self.owner.upgrade() else {
            return TransitionOutcome::stale(PhysicalCheckpointStartStale::RuntimeClosing).into();
        };
        owner.start(request, None)
    }
}
