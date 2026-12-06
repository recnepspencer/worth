//! Drop one Bridge projection only after the same Signal branch retires.
use super::{
    branch_projection::{BranchPosture, BridgeReadmittedAuthoredAssembly},
    BridgeAuthoredBranchDenial,
};
use worth_execution::ExecutionRequest;
use worth_proof::AdmittedCompositeSignalPublication;
use worth_signal::facade::durability::{SignalDurableBranchHandle, SignalDurableRetirementDenial};

#[derive(Debug)]
pub enum BridgeAuthoredBranchRetirementDenial {
    Projection(BridgeAuthoredBranchDenial),
    Signal(Box<SignalDurableRetirementDenial>),
}

impl BridgeReadmittedAuthoredAssembly {
    /// Retire a projection through the installed composing owner's exact grant.
    pub fn retire_composed_branch(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: SignalDurableBranchHandle,
        grant: AdmittedCompositeSignalPublication,
    ) -> Result<(), BridgeAuthoredBranchRetirementDenial> {
        use BridgeAuthoredBranchRetirementDenial as Denial;
        let branch = expected.descriptor().branch();
        let projection = self
            .branches
            .projection(branch)
            .map_err(Denial::Projection)?;
        let mut current = projection.serving(branch).map_err(Denial::Projection)?;
        let lowerings = std::sync::Arc::clone(&current.lowerings);
        let signal = current.signal_branch.clone();
        current.posture = BranchPosture::Retiring;
        drop(current);

        // Signal may call the durable medium. Publish outside the projection
        // contact and use the announced posture to exclude other changes.
        let retired =
            self.signal
                .mutation_port()
                .retire_composite_branch(request, expected, grant, || {
                    let lowerings = lowerings
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    for lowering in lowerings.values() {
                        lowering.release_signal_port();
                    }
                });
        {
            let mut current = projection
                .state
                .lock()
                .map_err(|_| Denial::Projection(BridgeAuthoredBranchDenial::Poisoned { branch }))?;
            current.posture = if retired.is_ok() {
                BranchPosture::Stopped
            } else {
                BranchPosture::Serving
            };
        }
        retired.map_err(|cause| Denial::Signal(Box::new(cause)))?;

        self.branches
            .signals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&signal);
        let slot = self
            .branches
            .slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&branch);
        drop((slot, projection));
        Ok(())
    }
}
