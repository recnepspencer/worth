//! Resolve the requested typed output root through the actual selected owner.
use super::*;
use worth_query_declaration::facade::application_program::ApplicationOutputGraphShape;
use worth_query_execution_contracts::facade::WorthQuerySelectedProgramOwnerDenial;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
impl<S: ApplicationSchema + 'static, P: ApplicationProgramDefinition<S>>
    WorthQueryProgramApplicationRuntime<S, P>
{
    pub fn validate_selected_output_root<R: ApplicationOutputGraphShape<S>>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        observation: &crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
    ) -> Result<(), WorthQuerySelectedProgramOwnerDenial> {
        use worth_query_execution_contracts::facade::WorthQuerySelectedProgramOwnerDenial as Denial;
        let selected = self
            .runtime()
            .select_application_read_observation(phase, observation)
            .map_err(Denial::ProductSelection)?;
        let owner = self.selected_program_owner(&selected)?;
        if !owner.owns_output_root(TypeId::of::<R>()) {
            return Err(Denial::UndeclaredOutputRoot);
        }
        Ok(())
    }
}
