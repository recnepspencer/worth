//! Match the original proposal on its retained occurrence.
use super::*;

impl<Schema, Operation, Input, Scope>
    WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
{
    #[allow(clippy::too_many_arguments)]
    pub(super) fn recover_proposal_replay(
        &self,
execution: &worth_execution::ExecutionRequest<'_, '_>,
        layout: &crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout,
        compiled: &crate::domain_computation::primary_graph::workflow::definition::CompiledWorkflowDefinition,
        observed: &super::super::workflow_instance_observation::ObservedWorkflowInstance,
        operation: &str,
        input_type: &str,
        input_identity: [u8; 32],
        source_identity: Option<[u8; 32]>,
        captured: &crate::domain_computation::primary_graph::WorkflowCapturedInputs,
    ) -> Result<
        (
            crate::domain_computation::primary_graph::workflow::instance::SelectedWorkflowTransition,
            Vec<WorthQueryApplicationObservedFact>,
        ),
        WorthQueryApplicationAttemptDenial,
    >{
        let mut match_found = None;
        let mut latest_occurrence = None;
        let replays = observed.replays.materialize();
        check_request_live(
            self.admission.publication_request(),
            "workflow proposal replay",
        )?;
        let observation_request = self.admission.publication_request();
        for transition in &observed.transitions {
            check_request_live(observation_request, "workflow proposal replay")?;
            let Some(replay) = usize::try_from(transition.settlement.occurrence())
                .ok()
                .and_then(|index| replays.get(index))
            else {
                continue;
            };
            let Ok(selected) = select_proposal_replay_transition(
                compiled,
                transition.settlement,
                operation,
                input_type,
                replay,
            ) else {
                continue;
            };
            let proposal = derive_captured_workflow_proposal(
                selected.identity(),
                operation,
                input_type,
                input_identity,
                source_identity,
                selected.node_path(),
                self.proposal_coverages(compiled, selected.node())?,
        crate::domain_computation::primary_graph::workflow::actor::record::WorkflowAdmittedActor::from_admission(&self.admission).entity(),
        captured.identity,
    );
            let proposal_facts = self.lease.handle().with_runtime(execution, |runtime| {
                observe_workflow_proposal(
                    execution,
                    runtime,
                    self.lease.snapshot(),
                    layout,
                    transition.entity,
                    &proposal,
                    observation_request,
                )
            });
            check_request_live(observation_request, "workflow proposal replay")?;
            match proposal_facts {
                Ok(proposal_facts) => {
                    let replace = latest_occurrence
                        .map(|prior| selected.occurrence() > prior)
                        .unwrap_or(true);
                    if replace {
                        latest_occurrence = Some(selected.occurrence());
                        match_found = Some((selected, proposal_facts));
                    }
                }
                // This candidate's retained proposal is not the replayed one;
                // another candidate's may be. None matching denies below.
                Err(_mismatch) => {}
            }
        }
        let Some((selected, proposal_facts)) = match_found else {
            return Err(denial(
                "workflow proposal replay does not match retained facts",
            ));
        };
        Ok((selected, proposal_facts))
    }
}
