//! Complete observed claim/result facts bind publication to the original issued claim.
use super::super::super::schema::data::Coordinates;
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        input: &RecordResult,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Model>, HandlerFailure<Denial>> {
        let model = reader.scope().clone();
        let id = model.entity_id();
        let model_ref = &input.data.claim.data.input.proposal.model;
        if reader.reader().runtime_instance_id() != model_ref.runtime
            || model_ref.occurrence
                != (Coordinates {
                    partition: id.partition_value(),
                    slot: id.local_slot_value(),
                    generation: id.generation_value(),
                })
        {
            return Err(HandlerFailure::Domain(Denial::ModelMismatch));
        }
        let principal = reader.operation_scope_binding().principal();
        if input.data.claim.data.principal
            != (Coordinates {
                partition: principal.partition_id(),
                slot: principal.local_slot(),
                generation: principal.generation(),
            })
        {
            return Err(HandlerFailure::Domain(Denial::PrincipalMismatch));
        }
        let observed = (|| -> Result<_, HandlerExecutionDenial> {
            if reader.field(
                &model,
                select_field::<_, _, _, String, _, _>(
                    ProposalRecords,
                    Model,
                    crate::proposal_acceptance::schema::storage_model::ModelFacts,
                    "ModelName",
                ),
            )? != Some(model_ref.label.clone())
            {
                return Ok(Err(Denial::ModelMismatch));
            }
            let mut matches = 0;
            for relation in reader
                .relations_from(ModelClaim::reference(), &model)
                .map_err(HandlerExecutionDenial::new)?
            {
                let claim = relation.to();
                let id = claim.entity_id();
                let occurrence = Coordinates {
                    partition: id.partition_value(),
                    slot: id.local_slot_value(),
                    generation: id.generation_value(),
                };
                if occurrence == input.data.claim.occurrence {
                    if reader.field(claim, select_field::<_, _, _, StoredClaim, _, _>(ProposalRecords, AcceptanceClaim, crate::proposal_acceptance::schema::storage_model::ClaimFacts, "ClaimData"))?.as_ref()
                        != Some(&input.data.claim.data)
                    {
                        return Ok(Err(Denial::ClaimMismatch));
                    }
                    matches += 1;
                }
            }
            if matches != 1 {
                return Ok(Err(Denial::ClaimMismatch));
            }
            for relation in reader
                .relations_from(ModelResult::reference(), &model)
                .map_err(HandlerExecutionDenial::new)?
            {
                if let Some(result) = reader.field(
                    relation.to(),
                    select_field::<_, _, _, StoredResult, _, _>(
                        ProposalRecords,
                        AcceptanceResult,
                        crate::proposal_acceptance::schema::storage_model::ResultFacts,
                        "ResultData",
                    ),
                )? {
                    if result.claim.occurrence == input.data.claim.occurrence {
                        return Ok(Err(Denial::AlreadyRecorded));
                    }
                    if result.claim.data.input.attempt == input.data.claim.data.input.attempt {
                        return Ok(Err(Denial::ConflictingResult));
                    }
                }
            }
            reader.mutation_target(&model).map(Ok)
        })();
        match observed {
            Ok(Ok(target)) => Ok(target),
            Ok(Err(cause)) => Err(HandlerFailure::Domain(cause)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &RecordResult,
        decision: WorthQueryInvariantMutationTarget<Schema, Model>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Recorded, HandlerFailure<Denial>> {
        let applied = (|| -> Result<(), HandlerExecutionDenial> {
            let model = writer
                .projected_entity(&decision)
                .map_err(HandlerExecutionDenial::new)?;
            let key = format!("result-{}", input.data.claim.data.input.attempt);
            let result = writer
                .create_entity_in_context(
                    &model,
                    AcceptanceResult::reference(),
                    WorthQueryApplicationEntityKey::new(key.clone())
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &result,
                    select_field::<_, _, _, String, _, _>(
                        ProposalRecords,
                        AcceptanceResult,
                        crate::proposal_acceptance::schema::storage_model::ResultFacts,
                        "ResultName",
                    ),
                    key.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &result,
                    select_field::<_, _, _, StoredResult, _, _>(
                        ProposalRecords,
                        AcceptanceResult,
                        crate::proposal_acceptance::schema::storage_model::ResultFacts,
                        "ResultData",
                    ),
                    input.data.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(ModelResult::reference(), key, &model, &result)
                .map_err(HandlerExecutionDenial::new)?;
            Ok(())
        })();
        match applied {
            Ok(()) => Ok(Recorded),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
