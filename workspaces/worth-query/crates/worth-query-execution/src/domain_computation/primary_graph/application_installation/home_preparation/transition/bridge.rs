//! B mappings retain the original Home's Bridge and Signal ownership.
use super::*;
impl<Schema: ApplicationSchemaComposition, Program>
    PreparedHomeProgramTransitionTarget<Schema, Program>
{
    pub fn prepare_home_program_bridge(
        &self,
        incumbent: &worth_runtime_bridge::facade::RuntimeBridge,
    ) -> Result<worth_runtime_bridge::facade::RuntimeBridge, WorthQueryPrimaryGraphInstallationDenial>
    {
        super::super::super::super::managed_bridge::home_definition::prepare_home_program_mappings(
            incumbent,
            &self._pending._state.installed,
            &self._pending._layout,
        )
    }
}
impl<Schema: ApplicationSchemaComposition, Program>
    PreparedHomeTransitionSignalProgram<Schema, Program>
{
    pub fn validate_runtime_authored_preservation(
        &self,
        incumbent: &worth_runtime_bridge::facade::BridgeReadmittedAuthoredAssembly,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), worth_runtime_bridge::facade::BridgeAuthoredPreservationDenial> {
        self.bindings
            .validate_runtime_authored_preservation(incumbent, execution)
    }

    pub fn prepare_authored_programme_handoff(
        &mut self,
        incumbent: &worth_runtime_bridge::facade::BridgeReadmittedAuthoredAssembly,
        target: &worth_runtime_world::facade::ProductBranchObservation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        worth_runtime_bridge::facade::BridgePreparedAuthoredProgrammeHandoff,
        worth_runtime_bridge::facade::BridgeAuthoredProgrammeHandoffDenial,
    > {
        incumbent.prepare_authored_programme_handoff(
            &self.builder,
            &mut self.bindings,
            target.basis().signal_basis(),
            execution,
        )
    }
}
