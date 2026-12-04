use super::*;
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
};

impl<Schema: ApplicationSchema, O, I, E>
    CurrentCommitProgram<'_, '_, '_, Schema, WorthQueryApplicationEffectProgram<Schema, O, I, E>>
{
    pub(super) fn plain_publication_posture(&self) -> Option<WorthQueryApplicationCommitDenial> {
        plain_publication_posture(self.program.read_set().admission())
    }

    pub(super) fn require_original_for_correction_disclosure(
        &self,
    ) -> Result<(), WorthQueryApplicationCommitOutcome> {
        let admission = self.program.read_set().admission();
        if admission
            .allowed_graph_contract()
            .aftermath()
            .is_some_and(|contract| contract.correction_disclosure().is_some())
            && admission.original_program().is_none()
        {
            return Err(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::application_program_required(),
            ));
        }
        Ok(())
    }
}

fn plain_publication_posture<Schema, Operation, Input, Scope>(
    admission: &crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<
        Schema,
        Operation,
        Input,
        Scope,
    >,
) -> Option<WorthQueryApplicationCommitDenial> {
    if admission.has_elevation_lifecycle_binding() {
        return Some(WorthQueryApplicationCommitDenial::elevation_transition_required());
    }
    if admission
        .allowed_graph_contract()
        .execution_posture()
        .requires_delegation_activation()
    {
        return Some(WorthQueryApplicationCommitDenial::delegation_activation_required());
    }
    if admission
        .allowed_graph_contract()
        .execution_posture()
        .requires_capability_revocation()
    {
        return Some(WorthQueryApplicationCommitDenial::capability_revocation_required());
    }
    None
}
