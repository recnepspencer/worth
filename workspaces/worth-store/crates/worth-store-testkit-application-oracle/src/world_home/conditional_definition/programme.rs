//! Whole-program fixtures retain the real Authored Signal assembly.
use super::*;

pub fn open_with_authored_programme(
    request: ApplicationHomeRequest,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<WorldHomeFixture, WorldHomeFixtureRefusal> {
    open_authored(request, execution, Some(false))
}


impl WorldHomeFixture {
    pub fn planned_programme_topology(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &worth_runtime_world::facade::ProductBranchObservation,
    ) -> Option<BridgePlannedProgrammeLeg> {
        let assembly = self.authored_assembly();
        let builder = programme_builder(assembly.serving_bridge(), Some(true));
        let mut bindings = Bindings(builder.retain_fresh_authored_bindings(execution).unwrap());
        assembly
            .prepare_authored_programme_handoff(
                &builder,
                &mut bindings,
                selected.basis().signal_basis(),
                execution,
            )
            .unwrap()
            .topology()
            .cloned()
    }

    pub fn selects_programme_topology(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        topology: &BridgePlannedProgrammeLeg,
    ) -> bool {
        let assembly = self.authored_assembly();
        let signal = assembly.signal_owner();
        let descriptor = signal.source_port().observe(root(&assembly)).unwrap();
        let authored = signal
            .read_definition_source(&descriptor, execution)
            .unwrap();
        topology.selects(&authored)
    }

    pub fn prepare_programme_signal_leg(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &worth_runtime_world::facade::ProductBranchObservation,
        topology: &BridgePlannedProgrammeLeg,
    ) -> BridgePreparedAuthoredSignalLeg {
        self.authored_assembly()
            .prepare_recorded_signal_leg(
                execution,
                &BridgePlannedSignalLeg::Programme(topology.clone()),
                selected.basis().signal_basis(),
            )
            .unwrap()
    }

}
