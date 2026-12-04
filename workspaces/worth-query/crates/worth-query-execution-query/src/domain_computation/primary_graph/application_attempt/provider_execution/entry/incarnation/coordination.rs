use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn require_program_incarnation<Operation, Input, Scope>(
        &self,
        program: &WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
    ) -> Result<(), WorthQueryApplicationCommitOutcome> {
        program.refuse_stale_home_authority(self.product_runtime.owner_ref().owner_identity())
            .map_err(|denial| WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::request_authority_denied(
                    worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::BasisAdmission,
                    &denial)))
    }
}
