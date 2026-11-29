//! Scope and membership are observed before minting the actual mutation target.
use super::super::schema::data::Coordinates;
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

fn coordinates<Entity>(entity: &WorthQueryInvariantEntityIdentity<Schema, Entity>) -> Coordinates {
    let id = entity.entity_id();
    Coordinates {
        partition: id.partition_value(),
        slot: id.local_slot_value(),
        generation: id.generation_value(),
    }
}
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        input: &RetentionEdit,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Target>, HandlerFailure<Denial>> {
        // This ordinary opaque read preserves the owner's decision-reuse restriction.
        if reader.reader().runtime_instance_id() != input.model.runtime {
            return Err(HandlerFailure::Domain(Denial::ForeignRuntime));
        }
        let model = reader.scope().clone();
        if coordinates(&model) != input.model.occurrence {
            return Err(HandlerFailure::Domain(Denial::ModelOccurrence));
        }
        let observed = (|| -> Result<_, HandlerExecutionDenial> {
            reader.field(
                &model,
                select_field::<_, _, _, String, _, _>(
                    ProposalRecords,
                    Model,
                    crate::proposal_acceptance::schema::storage_model::ModelFacts,
                    "ModelName",
                ),
            )?;
            for relation in reader
                .relations_from(ModelTarget::reference(), &model)
                .map_err(HandlerExecutionDenial::new)?
            {
                let target = relation.to();
                if coordinates(target) == input.target.occurrence {
                    if reader.field(target, select_field::<_, _, _, String, _, _>(ProposalRecords, Target, crate::proposal_acceptance::schema::storage_model::TargetFacts, "TargetName"))?
                        != Some(input.target.label.clone())
                    {
                        return Ok(None);
                    }
                    reader.field(target, select_field::<_, _, _, u64, _, _>(ProposalRecords, Target, crate::proposal_acceptance::schema::storage_model::TargetFacts, "Retention"))?;
                    return reader.mutation_target(target).map(Some);
                }
            }
            Ok(None)
        })();
        match observed {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denial::TargetMembership)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &RetentionEdit,
        decision: WorthQueryInvariantMutationTarget<Schema, Target>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        let effect = writer
            .projected_entity(&decision)
            .map_err(HandlerExecutionDenial::new)
            .and_then(|target| {
                writer
                    .write_field(&target, select_field::<_, _, _, u64, _, _>(ProposalRecords, Target, crate::proposal_acceptance::schema::storage_model::TargetFacts, "Retention"), input.days)
                    .map_err(HandlerExecutionDenial::new)
            });
        match effect {
            Ok(()) => Ok(Changed { days: input.days }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
